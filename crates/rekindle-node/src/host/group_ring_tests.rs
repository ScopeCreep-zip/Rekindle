use std::sync::Arc;

use rekindle_calls::group_ring::{canonical_roster, RingStart};
use rekindle_codec::capnp_codec::direct::{
    DirectBody, DmFrame, DmTypeId, FrameBody, RatchetBody, RatchetHeader, RingAck, RingBinding,
    RingCancel, RingOffer,
};
use rekindle_transport::operations::direct::{self, Called};
use rekindle_transport::operations::friend::FriendHost;
use rekindle_types::dto::group_ring::GroupRingLegState;
use rekindle_types::subscription_events::{CallEvent, Cursor, StreamFrame, SubscriptionEvent};

use super::adapters::{friends::HostFriends, group_dm::HostGroupDm};
use super::direct_tests::{ann, befriend, pending};
use super::group_dm_tests::{member, rendezvous_mint};
use super::Host;

#[path = "group_ring_quota_tests.rs"]
mod quota;

#[path = "group_ring_lifecycle_tests.rs"]
mod lifecycle;

#[path = "group_ring_scope_tests.rs"]
mod scope;

const GROUP: [u8; 16] = [16; 16];

struct RingFixture {
    _dir: tempfile::TempDir,
    host: Arc<Host>,
    owner: [u8; 32],
    friend: [u8; 32],
    offer: RingOffer,
}

async fn fixture() -> RingFixture {
    let dir = tempfile::tempdir().unwrap();
    let (host, owner) = ann(&dir).await;
    let friend = rekindle_crypto::Identity::from_secret_bytes(&[4; 32]).public_key_bytes();
    befriend(&host, owner, friend).await;
    let deps = HostGroupDm::open(&HostFriends::of(&host.ctx)).unwrap();
    let own = member(hex::encode(owner), 'a');
    let caller = member(hex::encode(friend), 'b');
    let other = member("c".repeat(64), 'c');
    let created = rekindle_dm::create(
        &deps,
        GROUP,
        "Raid",
        own,
        vec![caller, other],
        &format!("VLD0:{}", "Q".repeat(43)),
        &rendezvous_mint(),
    )
    .await
    .unwrap();
    let expires = HostFriends::of(&host.ctx).clock().now_ms_i64() + 30_000;
    let offer = RingStart {
        group: GROUP,
        initiator: hex::encode(friend),
        nonce: [3; 16],
        expires,
        kind: 0,
        invitees: vec![hex::encode(owner)],
        roster: canonical_roster(created.group.roster.members()),
    }
    .offer(0)
    .unwrap();
    RingFixture {
        _dir: dir,
        host,
        owner,
        friend,
        offer,
    }
}

impl RingFixture {
    fn cursor(&self) -> Cursor {
        self.host.ctx.journal.head()
    }

    async fn replay(&self, sender: [u8; 32], seq: u32, body: DirectBody) {
        pending(&self.host, self.owner, sender, seq, &body).await;
        direct::replay_unprocessed(&HostFriends::of(&self.host.ctx)).await;
    }

    fn incoming_since(&self, cursor: Cursor) -> usize {
        self.host
            .replay(cursor)
            .into_iter()
            .filter(|frame| {
                matches!(frame, StreamFrame::Event(e) if matches!(&e.event,
                    SubscriptionEvent::Call(CallEvent::Incoming { call_id, .. })
                        if call_id == &self.offer.binding.call_id
                ))
            })
            .count()
    }
}

#[tokio::test]
async fn replay_refused_after_presentation_and_after_session_restore() {
    let f = fixture().await;
    let _events = f.host.ctx.journal.subscribe_frontend();
    let cursor = f.cursor();
    let offer = DirectBody::RingOffer(f.offer.clone());
    f.replay(f.friend, 11, offer.clone()).await;
    assert_eq!(f.incoming_since(cursor), 1);
    f.replay(f.friend, 12, offer.clone()).await;
    f.host.ctx.group_rings.clear().await;
    f.replay(f.friend, 13, offer).await;
    assert_eq!(f.incoming_since(cursor), 1);
}

#[tokio::test]
async fn cancellation_tombstone_closes_the_offer_in_either_order() {
    for cancel_first in [true, false] {
        let f = fixture().await;
        let _events = f.host.ctx.journal.subscribe_frontend();
        let cursor = f.cursor();
        let offer = DirectBody::RingOffer(f.offer.clone());
        let cancel = DirectBody::RingCancel(RingCancel {
            terminal_seq: f.offer.binding.seq + 1,
            binding: f.offer.binding.clone(),
        });
        if !cancel_first {
            f.replay(f.friend, 21, offer.clone()).await;
        }
        f.replay(f.friend, 22, cancel).await;
        f.replay(f.friend, 23, offer).await;
        assert_eq!(f.incoming_since(cursor), usize::from(!cancel_first));
        assert!(f
            .host
            .join_group_ring(&f.offer.binding.call_id)
            .await
            .is_err());
    }
}

#[tokio::test]
async fn a_muted_caller_and_a_removed_roster_do_not_present() {
    let f = fixture().await;
    let _events = f.host.ctx.journal.subscribe_frontend();
    let cursor = f.cursor();
    f.host.mute_caller_temp(hex::encode(f.friend), 60_000).await;
    f.replay(f.friend, 31, DirectBody::RingOffer(f.offer.clone()))
        .await;
    assert_eq!(f.incoming_since(cursor), 0);
    f.host.ctx.call_mutes.clear();
    let deps = HostGroupDm::open(&HostFriends::of(&f.host.ctx)).unwrap();
    use rekindle_dm::GroupDmDeps;
    deps.delete_group(&GROUP).await.unwrap();
    f.replay(f.friend, 32, DirectBody::RingOffer(f.offer.clone()))
        .await;
    assert_eq!(f.incoming_since(cursor), 0);
}

#[tokio::test]
async fn ack_rejects_wrong_binding() {
    let f = fixture().await;
    let id = f
        .host
        .start_group_ring(GROUP, vec![hex::encode(f.friend)], false)
        .await
        .unwrap();
    let owner = hex::encode(f.owner);
    let payload = f
        .host
        .ctx
        .db
        .current()
        .unwrap()
        .call(move |conn| rekindle_db::repo::outbox::prefix_rows(conn, &owner, "signaling:"))
        .await
        .unwrap()
        .remove(0)
        .payload;
    let (_, body) = rekindle_outbox::unpack_signaling(&payload).unwrap();
    let Ok(DirectBody::RingOffer(offer)) = DirectBody::decode(DmTypeId::RingOffer, &body[2..])
    else {
        panic!("a ring offer");
    };
    let exact = offer.binding;
    let mut changed = exact.clone();
    changed.expires_at_ms -= 1;
    changed.call_id = RingBinding::committed_call_id(
        &changed.call_nonce,
        changed.expires_at_ms,
        &changed.group_id,
        &changed.initiator,
    );
    let bad = DirectBody::RingAck(RingAck {
        offer_seq: changed.seq,
        binding: changed,
    });
    f.replay(f.friend, 41, bad).await;
    let mut changed = exact.clone();
    changed.recipient_generation = [9; 16];
    let bad = DirectBody::RingAck(RingAck {
        offer_seq: changed.seq,
        binding: changed,
    });
    f.replay(f.friend, 42, bad).await;
    let other = rekindle_crypto::Identity::from_secret_bytes(&[5; 32]).public_key_bytes();
    befriend(&f.host, f.owner, other).await;
    for (index, changed) in [
        RingBinding {
            group_id: [7; 16],
            ..exact.clone()
        },
        RingBinding {
            initiator: hex::encode(other),
            ..exact.clone()
        },
        RingBinding {
            recipient: hex::encode(other),
            ..exact.clone()
        },
        RingBinding {
            initiator_generation: [9; 16],
            ..exact.clone()
        },
        RingBinding {
            call_nonce: [1; 16],
            ..exact.clone()
        },
        RingBinding {
            seq: exact.seq + 1,
            ..exact.clone()
        },
    ]
    .into_iter()
    .enumerate()
    {
        let mut changed = changed;
        changed.call_id = RingBinding::committed_call_id(
            &changed.call_nonce,
            changed.expires_at_ms,
            &changed.group_id,
            &changed.initiator,
        );
        f.replay(
            f.friend,
            200 + u32::try_from(index).unwrap(),
            DirectBody::RingAck(RingAck {
                offer_seq: changed.seq,
                binding: changed,
            }),
        )
        .await;
    }
    f.replay(
        other,
        209,
        DirectBody::RingAck(RingAck {
            offer_seq: exact.seq,
            binding: exact.clone(),
        }),
    )
    .await;
    assert!(DirectBody::RingAck(RingAck {
        binding: exact.clone(),
        offer_seq: exact.seq + 1,
    })
    .encode()
    .is_err());
    assert_eq!(
        f.host
            .group_ring_status(Some(&id), None)
            .await
            .unwrap()
            .legs[0]
            .state,
        GroupRingLegState::Pending
    );
    let captured = super::direct_call_tests::Captured::default();
    {
        let _capture = super::direct_call_tests::capture(&captured);
        f.replay(
            f.friend,
            43,
            DirectBody::RingAck(RingAck {
                offer_seq: exact.seq,
                binding: exact,
            }),
        )
        .await;
    }
    {
        let log = captured.0.lock();
        let lines = std::str::from_utf8(&log).unwrap();
        let ring_lines: Vec<_> = lines
            .lines()
            .filter(|line| line.contains("group ring ingress") || line.contains("ring settlement"))
            .collect();
        assert!(ring_lines
            .iter()
            .any(|line| line.contains("operation=RingAck")));
        assert!(ring_lines
            .iter()
            .any(|line| line.contains("outcome=\"confirmed\"")));
        for secret in [
            &id,
            &hex::encode(GROUP),
            &hex::encode(f.friend),
            &hex::encode(f.owner),
        ] {
            assert!(ring_lines.iter().all(|line| !line.contains(secret)));
        }
    }
    assert_eq!(
        f.host
            .group_ring_status(Some(&id), None)
            .await
            .unwrap()
            .legs[0]
            .state,
        GroupRingLegState::Confirmed
    );
    let owner = hex::encode(f.owner);
    let (work, cursors) = f
        .host
        .ctx
        .db
        .current()
        .unwrap()
        .call(move |conn| {
            let work = rekindle_db::repo::outbox::prefix_rows(conn, &owner, "signaling:")?.len();
            let cursors = rekindle_db::test_support::group_ring::count_cursors(conn, &owner)?;
            Ok((work, cursors))
        })
        .await
        .unwrap();
    assert_eq!((work, cursors), (0, 0));
}

#[tokio::test]
async fn a_claim_committed_before_publication_survives_losing_live_state() {
    let f = fixture().await;
    let _events = f.host.ctx.journal.subscribe_frontend();
    let cursor = f.cursor();
    let binding = f.offer.binding.clone();
    let bytes = DirectBody::RingAck(RingAck {
        offer_seq: binding.seq,
        binding: binding.clone(),
    })
    .encode()
    .unwrap();
    let now = HostFriends::of(&f.host.ctx).clock().now_ms_i64();
    let db = f.host.ctx.db.current().unwrap();
    let recorded = db
        .call(move |conn| {
            use rekindle_db::repo::group_ring::{record, RingReplayClaim};
            let tx = conn.transaction()?;
            let result = record(
                &tx,
                &RingReplayClaim {
                    owner: &binding.recipient,
                    group_id: &binding.group_id,
                    call_id: &binding.call_id,
                    initiator: &binding.initiator,
                    binding: &bytes,
                    expires_at: binding.expires_at_ms,
                },
                now,
                false,
            )?;
            tx.commit()?;
            Ok(result)
        })
        .await
        .unwrap();
    assert_eq!(recorded, rekindle_db::repo::group_ring::Recorded::Fresh);
    f.host.ctx.group_rings.clear().await;
    f.replay(f.friend, 228, DirectBody::RingOffer(f.offer.clone()))
        .await;
    assert_eq!(f.incoming_since(cursor), 1);
    f.replay(f.friend, 229, DirectBody::RingOffer(f.offer.clone()))
        .await;
    assert_eq!(f.incoming_since(cursor), 1);
}

#[tokio::test]
async fn uniform_offer_reply_bytes_with_overload_or_closed_session() {
    let f = fixture().await;
    let frame = DmFrame {
        type_id: DmTypeId::RingOffer,
        sender: f.friend,
        body: FrameBody::Ratchet(RatchetBody {
            header: RatchetHeader {
                dh: [0; 32],
                pn: 0,
                n: 0,
            },
            ciphertext: vec![0; 32],
        }),
    };
    let bytes = rekindle_transport::operations::dm::wire(&frame).unwrap();
    for _ in 0..64 {
        assert!(
            matches!(f.host.receive_direct_call(&bytes, None).await, Called::Answered(bytes) if bytes.is_empty())
        );
    }
    let dir = tempfile::tempdir().unwrap();
    let offline = super::direct_tests::started(&dir).await;
    assert!(
        matches!(offline.receive_direct_call(&bytes, None).await, Called::Answered(bytes) if bytes.is_empty())
    );
}

#[tokio::test]
async fn fresh_start_quotas_count_distinct_starts_across_state_restore() {
    let f = fixture().await;
    for _ in 0..2 {
        let id = f
            .host
            .start_group_ring(GROUP, vec![hex::encode(f.friend)], false)
            .await
            .unwrap();
        f.host.end_group_ring(&id, false).await.unwrap();
        f.host.ctx.group_rings.clear().await;
    }
    assert!(matches!(
        f.host
            .start_group_ring(GROUP, vec![hex::encode(f.friend)], false)
            .await,
        Err(rekindle_calls::CallError::GroupRingQuota)
    ));
}

#[tokio::test]
async fn fresh_start_quota_windows_are_directional_and_group_scoped() {
    use rekindle_calls::group_ring::quota::{admits, GROUP_RING_QUOTA_WINDOW_MS};
    use rekindle_db::repo::group_ring::quota::{charge, group_starts, pair_starts, Start};

    let f = fixture().await;
    let owner = hex::encode(f.owner);
    let peer = hex::encode(f.friend);
    let other = "c".repeat(64);
    f.host
        .ctx
        .db
        .current()
        .unwrap()
        .call(move |conn| {
            let tx = conn.transaction()?;
            let start = |group_id, call_id, initiator| Start {
                owner: &owner,
                group_id,
                call_id,
                initiator,
            };
            let first = start(&GROUP, "01", &owner);
            let other_group = [17; 16];
            let second = start(&other_group, "02", &owner);
            let received = start(&GROUP, "03", &peer);
            let third = start(&GROUP, "04", &other);
            let now = GROUP_RING_QUOTA_WINDOW_MS * 2;
            let before_edge = now - 1;
            charge(&tx, &first, &[peer.clone(), other.clone()], now)?;
            charge(&tx, &second, std::slice::from_ref(&peer), now + 1)?;
            charge(&tx, &received, std::slice::from_ref(&owner), now + 1)?;
            charge(&tx, &first, std::slice::from_ref(&peer), now + 2)?;
            assert_eq!(group_starts(&tx, &third, before_edge)?, 2);
            assert_eq!(pair_starts(&tx, &third, &owner, before_edge)?, 0);
            assert!(!admits(group_starts(&tx, &third, before_edge)?, 0));
            assert!(admits(group_starts(&tx, &third, now)?, 0));
            let across_groups = start(&[18; 16], "05", &owner);
            assert_eq!(pair_starts(&tx, &across_groups, &peer, before_edge)?, 2);
            assert_eq!(pair_starts(&tx, &across_groups, &peer, now)?, 1);
            assert_eq!(pair_starts(&tx, &across_groups, &other, before_edge)?, 1);
            assert_eq!(group_starts(&tx, &first, before_edge)?, 1);
            Ok(())
        })
        .await
        .unwrap();
}

#[test]
fn fresh_start_accepts_three_invitees_and_refuses_four() {
    use rekindle_calls::group_ring::check_selection;
    use rekindle_types::group_dm::GroupCallRoster;

    let identities: Vec<String> = (1..=5).map(|byte| hex::encode([byte; 32])).collect();
    let names = ['a', 'b', 'c', 'd', 'e'];
    let roster = || {
        GroupCallRoster::Held(
            identities
                .iter()
                .cloned()
                .zip(names)
                .map(|(key, name)| member(key, name))
                .collect(),
        )
    };
    let owner = &identities[0];
    let invitees = identities[1..4].to_vec();
    assert_eq!(
        check_selection(roster(), owner, invitees.clone())
            .unwrap()
            .1,
        invitees
    );
    assert!(matches!(
        check_selection(roster(), owner, identities[1..].to_vec()),
        Err(rekindle_calls::CallError::GroupRingCapacity)
    ));
}

#[tokio::test]
async fn reoffer_does_not_extend_expiry() {
    let f = fixture().await;
    let _events = f.host.ctx.journal.subscribe_frontend();
    let cursor = f.cursor();
    f.replay(f.friend, 51, DirectBody::RingOffer(f.offer.clone()))
        .await;
    let mut longer = f.offer.clone();
    longer.binding.expires_at_ms += 1_000;
    assert!(DirectBody::RingOffer(longer).encode().is_err());
    assert_eq!(f.incoming_since(cursor), 1);
}

#[tokio::test]
async fn retention_at_expiry_preserves_the_terminal_marker_until_its_deadline() {
    let f = fixture().await;
    let binding = f.offer.binding.clone();
    let deadline = binding.expires_at_ms;
    f.replay(
        f.friend,
        61,
        DirectBody::RingCancel(RingCancel {
            terminal_seq: binding.seq + 1,
            binding,
        }),
    )
    .await;
    f.host.ctx.group_rings.clear().await;
    let owner = hex::encode(f.owner);
    let db = f.host.ctx.db.current().unwrap();
    let (early, due) = db
        .call(move |conn| {
            use rekindle_db::repo::group_ring::prune;
            Ok((
                prune(conn, &owner, deadline - 1)?,
                prune(conn, &owner, deadline)?,
            ))
        })
        .await
        .unwrap();
    assert_eq!((early, due), (0, 1));
}

fn decode_work(payload: &[u8]) -> DirectBody {
    let (_, data) = rekindle_outbox::unpack_signaling(payload).unwrap();
    let (prefix, body) = data.split_first_chunk::<2>().unwrap();
    let kind = DmTypeId::from_u16(u16::from_be_bytes(*prefix)).unwrap();
    DirectBody::decode(kind, body).unwrap()
}
