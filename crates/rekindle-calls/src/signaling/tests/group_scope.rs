//! A group call names the group DM it belongs to (plan E4.1): the start
//! is refused unless every invitee is in that group's roster, and a
//! receiver rings it as that group's call only when the sender and every
//! invitee are in its own copy of the roster.

use std::collections::{HashMap, HashSet};

use rekindle_codec::capnp_codec::direct::{DirectBody, DmTypeId, RingBinding};
use rekindle_crypto::identity::{key_fingerprint, short_key_fingerprint};
use rekindle_types::group_dm::{GroupCallRoster, GroupDmRosterMember};
use rekindle_types::subscription_events::CallParticipant;

use super::mocks::MockDeps;
use crate::group_ring::{canonical_roster, check_offer, check_selection, OfferCheck, RingStart};
use crate::group_state::{GroupCallState, GroupCallStatus};
use crate::signaling::deps::{named_participants, CallSignalingDeps};
use crate::signaling::GroupCallRegistry;
use crate::signaling::{start_group_call, CallSignalEvent};
use crate::state::CallKind;
use crate::CallError;

fn rosters(deps: &MockDeps, groups: &[(&str, &[&str])]) {
    *deps.group_rosters.lock() = groups
        .iter()
        .map(|(g, m)| {
            (
                (*g).to_owned(),
                m.iter()
                    .map(|&key| GroupDmRosterMember {
                        membership_generation: [1; 16],
                        identity: key.into(),
                        display_name: "Roster name".into(),
                        profile_record_key: String::new(),
                    })
                    .collect(),
            )
        })
        .collect::<HashMap<_, _>>();
}

fn offers(deps: &MockDeps) -> Vec<(String, DirectBody)> {
    deps.with(|s| s.sent.clone())
}

fn incoming_group(deps: &MockDeps) -> Vec<Option<String>> {
    deps.emitted_events()
        .into_iter()
        .filter_map(|e| match e {
            CallSignalEvent::IncomingGroupCall { group_id, .. } => Some(group_id),
            _ => None,
        })
        .collect()
}

fn incoming_names(deps: &MockDeps) -> (String, Vec<CallParticipant>) {
    deps.emitted_events()
        .into_iter()
        .find_map(|event| match event {
            CallSignalEvent::IncomingGroupCall {
                initiator_display_name,
                participants,
                ..
            } => Some((initiator_display_name, participants)),
            _ => None,
        })
        .expect("incoming group call")
}

const FIXTURE_NOW: i64 = 1_000;
const FIXTURE_EXPIRY: i64 = FIXTURE_NOW + 32_000;

async fn start_verified(
    deps: &MockDeps,
    selected: Vec<String>,
    kind: CallKind,
    group_id: &str,
) -> Result<String, CallError> {
    let initiator = deps.owner_key()?;
    let (roster, invitees) =
        check_selection(deps.group_roster(group_id).await?, &initiator, selected)?;
    let group: [u8; 16] = hex::decode(group_id).unwrap().try_into().unwrap();
    let nonce = [1; 16];
    let call_id = RingBinding::committed_call_id(&nonce, FIXTURE_EXPIRY, &group, &initiator);
    let participants = named_participants(
        deps,
        &std::iter::once(initiator.clone())
            .chain(invitees.iter().cloned())
            .collect::<Vec<_>>(),
        &initiator,
        &roster,
    )?;
    let start = RingStart {
        group,
        initiator,
        nonce,
        expires: FIXTURE_EXPIRY,
        kind: kind.as_u8(),
        roster: canonical_roster(&roster),
        invitees,
    };
    deps.emit_event(CallSignalEvent::GroupCallStarted {
        call_id: call_id.clone(),
        kind: start.kind,
        participants,
        expires_at_ms: FIXTURE_EXPIRY as u64,
        group_id: Some(group_id.to_owned()),
    });
    for (index, recipient) in start.invitees.iter().enumerate() {
        deps.send_to_peer(recipient, DirectBody::RingOffer(start.offer(index)?))
            .await?;
    }
    Ok(call_id)
}

async fn receive_verified(deps: &MockDeps, sender: &str, wire: DirectBody) {
    let bytes = wire.encode().unwrap();
    let DirectBody::RingOffer(offer) = DirectBody::decode(DmTypeId::RingOffer, &bytes).unwrap()
    else {
        panic!("expected a verified offer");
    };
    let owner = deps.owner_key().unwrap();
    let group_id = hex::encode(offer.binding.group_id);
    let GroupCallRoster::Held(roster) = deps.group_roster(&group_id).await.unwrap() else {
        return;
    };
    if check_offer(&offer, &roster, sender, &owner, FIXTURE_NOW) != OfferCheck::Current {
        return;
    }
    let call_id = offer.binding.call_id;
    let participants: Vec<_> = std::iter::once(sender.to_owned())
        .chain(offer.invitees)
        .collect();
    let named = named_participants(deps, &participants, &owner, &roster).unwrap();
    deps.group_registry().insert(GroupCallState {
        call_id: call_id.clone(),
        initiator_pubkey: sender.to_owned(),
        kind: offer.kind,
        participants,
        accepted: HashSet::new(),
        our_x25519_secret: None,
        call_key: None,
        status: GroupCallStatus::Incoming,
        group_id: Some(group_id.clone()),
    });
    deps.emit_event(CallSignalEvent::IncomingGroupCall {
        call_id,
        initiator_public_key: sender.to_owned(),
        initiator_display_name: named[0].display_name.clone(),
        group_id: Some(group_id),
        participants: named,
        kind: offer.kind,
        expires_at_ms: FIXTURE_EXPIRY as u64,
    });
}

#[tokio::test]
async fn a_group_scoped_start_with_a_non_member_is_refused() {
    let (alice, bob, carol) = (
        MockDeps::with_identity([1; 32]),
        MockDeps::with_identity([2; 32]),
        MockDeps::with_identity([3; 32]),
    );
    let (a, b, c) = (
        alice.owner_key().unwrap(),
        bob.owner_key().unwrap(),
        carol.owner_key().unwrap(),
    );
    rosters(
        &alice,
        &[(
            "01010101010101010101010101010101",
            &[a.as_str(), b.as_str()],
        )],
    );
    let refused = start_verified(
        &alice,
        vec![b.clone(), c.clone()],
        CallKind::Audio,
        "01010101010101010101010101010101",
    )
    .await;
    let refusal = refused.expect_err("a non-member cannot be invited");
    assert!(
        matches!(refusal, CallError::NotInGroup(_))
            && !refusal.to_string().contains(&c)
            && !refusal
                .to_string()
                .contains("01010101010101010101010101010101")
    );
    assert_eq!(offers(&alice).len(), 0, "a refused start sends nothing");

    // A buddy-list group call (no group) invites anyone, as before.
    start_group_call(&*alice, vec![b.clone(), c.clone()], CallKind::Audio)
        .await
        .expect("a buddy-list group call starts");
    let participants = alice
        .emitted_events()
        .into_iter()
        .find_map(|event| match event {
            CallSignalEvent::GroupCallStarted { participants, .. } => Some(participants),
            _ => None,
        })
        .expect("outgoing group call");
    let unknown = participants.iter().find(|row| row.public_key == c).unwrap();
    assert_eq!(
        unknown.display_name,
        short_key_fingerprint(&hex::decode(&c).unwrap())
    );
    assert_ne!(unknown.display_name, c);
    assert!(!unknown.is_self);

    let sent = offers(&alice);
    assert_eq!(sent.len(), 2);
    assert!(sent.iter().all(|(_, body)| matches!(body,
        DirectBody::GroupCallOffer(o) if o.group_id.is_none())));
}

#[tokio::test]
async fn a_call_in_one_of_two_same_member_groups_rings_with_its_own_group_id() {
    let (alice, bob) = (
        MockDeps::with_identity([1; 32]),
        MockDeps::with_identity([2; 32]),
    );
    let (a, b) = (alice.owner_key().unwrap(), bob.owner_key().unwrap());
    *alice.own_name.lock() = "Alice profile".into();
    *bob.own_name.lock() = "Bob profile".into();
    alice
        .friend_names
        .lock()
        .insert(a.clone(), "Wrong self alias".into());
    bob.friend_names.lock().insert(a.clone(), "Alice".into());
    let same: &[&str] = &[a.as_str(), b.as_str()];
    rosters(
        &alice,
        &[
            ("01010101010101010101010101010101", same),
            ("02020202020202020202020202020202", same),
        ],
    );
    rosters(
        &bob,
        &[
            ("01010101010101010101010101010101", same),
            ("02020202020202020202020202020202", same),
        ],
    );
    let call_id = start_verified(
        &alice,
        vec![b.clone()],
        CallKind::Audio,
        "02020202020202020202020202020202",
    )
    .await
    .expect("a member starts the group's call");
    // The starter's own ring, with its group: what a group window's Cancel
    // ends (plan E4.1).
    let started: Vec<_> = alice
        .emitted_events()
        .into_iter()
        .filter_map(|e| match e {
            CallSignalEvent::GroupCallStarted {
                call_id,
                group_id,
                participants,
                ..
            } => Some((call_id, group_id, participants)),
            _ => None,
        })
        .collect();
    assert_eq!(
        started,
        vec![(
            call_id,
            Some("02020202020202020202020202020202".to_owned()),
            vec![
                CallParticipant {
                    public_key: a.clone(),
                    display_name: "Alice profile".into(),
                    is_self: true,
                },
                CallParticipant {
                    public_key: b.clone(),
                    display_name: "Roster name".into(),
                    is_self: false,
                },
            ],
        )]
    );
    let (to, offer) = offers(&alice).pop().expect("one offer");
    assert_eq!(to, b);
    receive_verified(&bob, &a, offer).await;
    assert_eq!(
        incoming_group(&bob),
        vec![Some("02020202020202020202020202020202".to_owned())]
    );
    let (caller, participants) = incoming_names(&bob);
    assert_eq!(caller, "Alice");
    assert_eq!(
        participants,
        [
            CallParticipant {
                public_key: a,
                display_name: "Alice".into(),
                is_self: false,
            },
            CallParticipant {
                display_name: "Bob profile".into(),
                is_self: true,
                public_key: b,
            },
        ],
    );
}

#[tokio::test]
async fn incoming_group_names_use_the_receivers_roster_and_fingerprint() {
    let (alice, bob, carol) = (
        MockDeps::with_identity([1; 32]),
        MockDeps::with_identity([2; 32]),
        MockDeps::with_identity([3; 32]),
    );
    let (a, b, c) = (
        alice.owner_key().unwrap(),
        bob.owner_key().unwrap(),
        carol.owner_key().unwrap(),
    );
    let members: &[&str] = &[&a, &b, &c];
    rosters(&alice, &[("03030303030303030303030303030303", members)]);
    rosters(&bob, &[("03030303030303030303030303030303", members)]);
    {
        let mut rosters = bob.group_rosters.lock();
        let roster = rosters.get_mut("03030303030303030303030303030303").unwrap();
        roster[0].display_name = "Alice in Bob's roster".into();
        roster[2].display_name = c.get(..8).unwrap().into();
    }
    bob.friend_names.lock().extend([
        (a.clone(), key_fingerprint(&hex::decode(&a).unwrap())),
        (c.clone(), c.clone()),
    ]);
    start_verified(
        &alice,
        vec![b.clone(), c.clone()],
        CallKind::Video,
        "03030303030303030303030303030303",
    )
    .await
    .expect("a member starts the group's call");
    let (_, offer) = offers(&alice)
        .into_iter()
        .find(|(to, _)| *to == b)
        .expect("Bob's offer");
    receive_verified(&bob, &a, offer).await;
    let (caller, participants) = incoming_names(&bob);
    assert_eq!(caller, "Alice in Bob's roster");
    assert_eq!(participants[0].display_name, caller);
    assert_eq!(participants[2].public_key, c);
    assert_eq!(
        participants[2].display_name,
        short_key_fingerprint(&hex::decode(&c).unwrap())
    );
}

#[tokio::test]
async fn a_forged_group_id_from_a_non_member_is_refused() {
    let (alice, bob, carol) = (
        MockDeps::with_identity([1; 32]),
        MockDeps::with_identity([2; 32]),
        MockDeps::with_identity([3; 32]),
    );
    let (a, b, c) = (
        alice.owner_key().unwrap(),
        bob.owner_key().unwrap(),
        carol.owner_key().unwrap(),
    );
    // Bob's group g1 is Alice and Bob; Carol claims it from her own copy.
    rosters(
        &bob,
        &[(
            "01010101010101010101010101010101",
            &[a.as_str(), b.as_str()],
        )],
    );
    rosters(
        &carol,
        &[(
            "01010101010101010101010101010101",
            &[c.as_str(), b.as_str()],
        )],
    );
    start_verified(
        &carol,
        vec![b.clone()],
        CallKind::Audio,
        "01010101010101010101010101010101",
    )
    .await
    .expect("carol's own check passes on her forged roster");
    let (_, offer) = offers(&carol).pop().expect("one offer");
    receive_verified(&bob, &c, offer).await;
    assert_eq!(
        incoming_group(&bob).len(),
        0,
        "a non-member's group call never rings"
    );
    assert_eq!(
        bob.group_registry.list_ids(),
        [] as [std::string::String; 0]
    );
}

#[tokio::test]
async fn a_pending_invitee_is_refused_with_the_reason_its_view_serves() {
    use rekindle_types::group_dm::group_call_refused;

    let (alice, bob, carol) = (
        MockDeps::with_identity([1; 32]),
        MockDeps::with_identity([2; 32]),
        MockDeps::with_identity([3; 32]),
    );
    let (a, b, c) = (
        alice.owner_key().unwrap(),
        bob.owner_key().unwrap(),
        carol.owner_key().unwrap(),
    );
    // Carol holds only the invite to g1; its view serves this reason.
    carol
        .invited_groups
        .lock()
        .insert("01010101010101010101010101010101".to_owned());
    let served = group_call_refused(
        &carol
            .group_roster("01010101010101010101010101010101")
            .await
            .unwrap(),
        &c,
    )
    .expect("a pending invitee may not call");
    assert_eq!(served, "accept the invite first");
    let refused = start_verified(
        &carol,
        vec![a.clone(), b.clone()],
        CallKind::Audio,
        "01010101010101010101010101010101",
    )
    .await
    .expect_err("a pending invitee's start is refused");
    assert_eq!(
        refused.to_string(),
        served,
        "the refusal is the served reason"
    );
    assert_eq!(offers(&carol).len(), 0, "a refused start sends nothing");

    // Alice is on g1's roster with company: no reason, and the start goes.
    let roster = [a.as_str(), b.as_str(), c.as_str()];
    rosters(&alice, &[("01010101010101010101010101010101", &roster)]);
    assert_eq!(
        group_call_refused(
            &alice
                .group_roster("01010101010101010101010101010101")
                .await
                .unwrap(),
            &a
        ),
        None
    );
    start_verified(
        &alice,
        vec![b.clone(), c.clone()],
        CallKind::Audio,
        "01010101010101010101010101010101",
    )
    .await
    .expect("a full member starts the group's call");
    assert_eq!(offers(&alice).len(), 2);

    // Alone on the roster: the served reason, and the start refuses it too.
    rosters(&bob, &[("01010101010101010101010101010101", &[b.as_str()])]);
    let alone = group_call_refused(
        &bob.group_roster("01010101010101010101010101010101")
            .await
            .unwrap(),
        &b,
    )
    .unwrap();
    let refused = start_verified(
        &bob,
        vec![a.clone()],
        CallKind::Audio,
        "01010101010101010101010101010101",
    )
    .await
    .expect_err("no one else to call");
    assert_eq!(refused.to_string(), alone);
}
