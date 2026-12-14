use rekindle_calls::CallError;
use rekindle_db::repo::group_dms::{self, GroupDmRow};
use rekindle_ipc::protocol::{GroupDmRequest, IpcRequest, IpcResponse};
use rekindle_ipc::{Caller, HostApi};
use rekindle_types::dto::group_dm::GroupDmView;
use rekindle_types::group_dm::GroupDmRosterMember;
use rekindle_types::subscription_events::CallParticipant;

use super::{
    ann, befriend, decode_work, direct, member, pending, CallEvent, Cursor, DirectBody, Host,
    HostFriends, StreamFrame, SubscriptionEvent,
};

async fn held(host: &Host, owner: [u8; 32], group: [u8; 16], roster: Vec<GroupDmRosterMember>) {
    host.ctx
        .db
        .current()
        .unwrap()
        .call(move |conn| {
            group_dms::insert(
                conn,
                &hex::encode(owner),
                &GroupDmRow {
                    group_id: hex::encode(group),
                    name: "Raid".into(),
                    roster,
                    epoch: 1,
                    created_at: 1,
                    origin_peer: None,
                    favourite: false,
                },
            )
        })
        .await
        .unwrap();
}

fn calls(host: &Host, cursor: Cursor) -> Vec<CallEvent> {
    host.replay(cursor)
        .into_iter()
        .filter_map(|frame| match frame {
            StreamFrame::Event(event) => match event.event {
                SubscriptionEvent::Call(call) => Some(call),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

async fn offers(host: &Host, owner: [u8; 32]) -> Vec<DirectBody> {
    host.ctx
        .db
        .current()
        .unwrap()
        .call(move |conn| {
            rekindle_db::repo::outbox::prefix_rows(conn, &hex::encode(owner), "signaling:")
        })
        .await
        .unwrap()
        .into_iter()
        .map(|row| decode_work(&row.payload))
        .collect()
}

async fn ingress(host: &Host, owner: [u8; 32], sender: [u8; 32], body: &DirectBody) {
    pending(host, owner, sender, 98, body).await;
    direct::replay_unprocessed(&HostFriends::of(&host.ctx)).await;
}

fn row(key: &str, name: &str, is_self: bool) -> CallParticipant {
    CallParticipant {
        public_key: key.to_owned(),
        display_name: name.to_owned(),
        is_self,
    }
}

#[tokio::test]
async fn host_scoped_start_refuses_a_non_member_without_sending() {
    let f = super::fixture().await;
    let outsider = "d".repeat(64);
    let result = f
        .host
        .start_group_ring(
            super::GROUP,
            vec![hex::encode(f.friend), outsider.clone()],
            false,
        )
        .await
        .unwrap_err();
    assert!(matches!(result, CallError::NotInGroup(_)));
    assert!(!result.to_string().contains(&outsider));
    assert!(!result.to_string().contains(&hex::encode(super::GROUP)));
    assert_eq!(offers(&f.host, f.owner).await.len(), 0);
}

async fn nickname(host: &Host, peer: &str, name: &str) {
    let response = host
        .call(
            Caller::shell(),
            IpcRequest::FriendSetNickname {
                public_key: peer.to_owned(),
                nickname: Some(name.to_owned()),
            },
        )
        .await;
    assert!(matches!(response, IpcResponse::Ok { .. }));
}

#[tokio::test]
async fn host_scoped_ring_preserves_group_and_receiver_names() {
    let (a_dir, b_dir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (alice, a) = ann(&a_dir).await;
    let (bob, b) = ann(&b_dir).await;
    befriend(&alice, a, b).await;
    befriend(&bob, b, a).await;
    let (ak, bk) = (hex::encode(a), hex::encode(b));
    super::lifecycle::restart(&bob, b).await;
    nickname(&bob, &ak, "Alice from friends").await;
    alice
        .ctx
        .session
        .write()
        .as_mut()
        .unwrap()
        .identity
        .display_name = "Alice profile".into();
    bob.ctx
        .session
        .write()
        .as_mut()
        .unwrap()
        .identity
        .display_name = "Bob profile".into();
    let mut a_row = member(ak.clone(), 'a');
    let mut b_row = member(bk.clone(), 'b');
    a_row.display_name = "Receiver's roster name".into();
    b_row.display_name = "Caller’s roster name".into();

    let roster = vec![a_row.clone(), b_row.clone()];
    for group in [[1; 16], [2; 16]] {
        held(&alice, a, group, roster.clone()).await;
        held(&bob, b, group, roster.clone()).await;
    }
    let send_from = alice.ctx.journal.head();
    let receive_from = bob.ctx.journal.head();
    let _receiving = bob.ctx.journal.subscribe_frontend();
    let id = alice
        .start_group_ring([2; 16], vec![bk.clone()], false)
        .await
        .unwrap();
    let started: Vec<_> = calls(&alice, send_from)
        .into_iter()
        .filter_map(|event| match event {
            CallEvent::GroupStarted {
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
        [(
            id.clone(),
            Some("02".repeat(16)),
            vec![
                row(&ak, "Alice profile", true),
                row(&bk, "Caller’s roster name", false)
            ]
        )]
    );
    let out = offers(&alice, a).await;
    assert_eq!(out.len(), 1);
    assert!(matches!(&out[0], DirectBody::RingOffer(offer) if offer.binding.recipient == bk));
    ingress(&bob, b, a, &out[0]).await;
    let incoming: Vec<_> = calls(&bob, receive_from)
        .into_iter()
        .filter_map(|event| match event {
            CallEvent::Incoming {
                call_id,
                group_id,
                display_name,
                participants,
                ..
            } => Some((call_id, group_id, display_name, participants)),
            _ => None,
        })
        .collect();
    assert_eq!(
        incoming,
        [(
            id,
            Some("02".repeat(16)),
            "Alice from friends".into(),
            vec![
                row(&ak, "Alice from friends", false),
                row(&bk, "Bob profile", true)
            ]
        )]
    );

    let fingerprint = rekindle_crypto::identity::key_fingerprint(&a);
    nickname(&bob, &ak, &fingerprint).await;
    let ck = "c7".repeat(32);
    let mut c_row = member(ck.clone(), 'c');
    c_row.display_name = ck.get(..8).unwrap().to_owned();
    let roster = vec![a_row, b_row, c_row];
    held(&alice, a, [3; 16], roster.clone()).await;
    held(&bob, b, [3; 16], roster).await;
    let _id = alice
        .start_group_ring([3; 16], vec![bk.clone(), ck.clone()], true)
        .await
        .unwrap();
    let sent = offers(&alice, a).await;
    let offer = sent
        .iter()
        .find(|body| {
            matches!(body, DirectBody::RingOffer(offer)
        if offer.binding.group_id == [3; 16] && offer.binding.recipient == bk)
        })
        .unwrap();
    let cursor = bob.ctx.journal.head();
    ingress(&bob, b, a, offer).await;
    let (caller, participants) = calls(&bob, cursor)
        .into_iter()
        .find_map(|event| match event {
            CallEvent::Incoming {
                display_name,
                participants,
                ..
            } => Some((display_name, participants)),
            _ => None,
        })
        .unwrap();
    assert_eq!(caller, "Receiver's roster name");
    assert_eq!(participants[0].display_name, caller);
    assert_eq!(participants[2].public_key, ck);
    assert_eq!(
        participants[2].display_name,
        rekindle_crypto::identity::short_key_fingerprint(&hex::decode(&ck).unwrap())
    );
}

#[tokio::test]
async fn host_scoped_ingress_refuses_an_authenticated_off_roster_caller() {
    let (a_dir, b_dir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (forger, forged) = ann(&a_dir).await;
    let (callee, recipient) = ann(&b_dir).await;
    befriend(&forger, forged, recipient).await;
    befriend(&callee, recipient, forged).await;
    let group = [23; 16];
    let member_b = member(hex::encode(recipient), 'b');
    held(
        &forger,
        forged,
        group,
        vec![member(hex::encode(forged), 'f'), member_b.clone()],
    )
    .await;
    held(
        &callee,
        recipient,
        group,
        vec![member("a1".repeat(32), 'a'), member_b],
    )
    .await;
    let _events = callee.ctx.journal.subscribe_frontend();
    let cursor = callee.ctx.journal.head();
    let id = forger
        .start_group_ring(group, vec![hex::encode(recipient)], false)
        .await
        .unwrap();
    let sent = offers(&forger, forged).await;
    assert_eq!(sent.len(), 1);
    ingress(&callee, recipient, forged, &sent[0]).await;
    assert!(calls(&callee, cursor).is_empty());
    assert!(!callee.owns_group_ring(&id).await);
}

async fn served(host: &Host, group: [u8; 16]) -> Option<String> {
    let IpcResponse::Ok { data, .. } = host
        .call(Caller::shell(), IpcRequest::GroupDm(GroupDmRequest::List))
        .await
    else {
        panic!("the Host serves its group list")
    };
    let views: Vec<GroupDmView> = serde_json::from_value(data).unwrap();
    views
        .into_iter()
        .find(|view| view.group_id == hex::encode(group))
        .unwrap()
        .call_refused
}

#[tokio::test]
async fn host_scoped_start_agrees_with_pending_alone_and_allowed_views() {
    use rekindle_dm::GroupDmDeps as _;

    let f = super::fixture().await;
    let (dir, pending_dir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (caller, owner) = ann(&dir).await;
    let (guest, invitee) = ann(&pending_dir).await;
    let third = f.friend;
    let group = [25; 16];
    let deps = super::HostGroupDm::open(&HostFriends::of(&caller.ctx)).unwrap();
    let created = rekindle_dm::create(
        &deps,
        group,
        "Raid",
        member(hex::encode(owner), 'a'),
        vec![
            member(hex::encode(invitee), 'b'),
            member(hex::encode(third), 'c'),
        ],
        &format!("VLD0:{}", "Q".repeat(43)),
        &super::rendezvous_mint(),
    )
    .await
    .unwrap();
    let guest_deps = super::HostGroupDm::open(&HostFriends::of(&guest.ctx)).unwrap();
    guest_deps
        .stash_invite(&rekindle_dm::PendingInvite {
            from: hex::encode(owner),
            invite: created
                .invites
                .iter()
                .find(|invite| invite.to.contains(&hex::encode(invitee)))
                .unwrap()
                .frame
                .clone(),
        })
        .await
        .unwrap();
    let reason = served(&guest, group).await.unwrap();
    assert_eq!(reason, "accept the invite first");
    assert_eq!(
        guest
            .start_group_ring(group, vec![hex::encode(owner), hex::encode(third)], false)
            .await
            .unwrap_err()
            .to_string(),
        reason
    );
    assert_eq!(offers(&guest, invitee).await.len(), 0);

    befriend(&caller, owner, invitee).await;
    befriend(&caller, owner, third).await;
    assert_eq!(served(&caller, group).await, None);
    caller
        .start_group_ring(group, vec![hex::encode(invitee), hex::encode(third)], false)
        .await
        .unwrap();
    assert_eq!(offers(&caller, owner).await.len(), 2);

    let alone = [26; 16];
    held(
        &guest,
        invitee,
        alone,
        vec![member(hex::encode(invitee), 'b')],
    )
    .await;
    let reason = served(&guest, alone).await.unwrap();
    assert_eq!(
        guest
            .start_group_ring(alone, vec![hex::encode(owner)], false)
            .await
            .unwrap_err()
            .to_string(),
        reason
    );
}
