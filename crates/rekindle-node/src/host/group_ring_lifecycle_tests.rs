use std::time::Duration;

use rekindle_ipc::protocol::{skin, IpcRequest, IpcResponse};
use rekindle_ipc::{Caller, HostApi};
use rekindle_transport::operations::friend::ParticipantGate;
use rekindle_types::dto::group_ring::GroupCallControl;
use rekindle_types::intent::IntentProof;

use super::{fixture, DirectBody, HostFriends, RingFixture, GROUP};

pub(super) async fn restart(host: &super::Host, owner: [u8; 32]) {
    for request in [
        IpcRequest::from(rekindle_ipc::protocol::identity::Lock),
        IpcRequest::from(rekindle_ipc::protocol::identity::Unlock {
            identity: hex::encode(owner),
            proof: rekindle_types::unlock::UnlockProof::Passphrase(
                rekindle_test_fixtures::PASSPHRASE.into(),
            ),
        }),
    ] {
        let response = match host.call(Caller::shell(), request).await {
            IpcResponse::IntentRequired(review) => {
                host.call(
                    Caller::shell(),
                    IpcRequest::IntentCommit {
                        intent_id: review.intent_id,
                        proof: IntentProof::Commit,
                    },
                )
                .await
            }
            response => response,
        };
        assert!(matches!(response, IpcResponse::Ok { .. }), "{response:?}");
    }
}

pub(super) async fn work(f: &RingFixture) -> Vec<DirectBody> {
    let owner = hex::encode(f.owner);
    let rows = f
        .host
        .ctx
        .db
        .current()
        .unwrap()
        .call(move |conn| rekindle_db::repo::outbox::prefix_rows(conn, &owner, "signaling:"))
        .await
        .unwrap();
    rows.into_iter()
        .map(|row| super::decode_work(&row.payload))
        .collect()
}

#[tokio::test]
async fn a_ring_requires_a_live_consumer() {
    let f = fixture().await;
    let internal = f.host.ctx.journal.subscribe_internal();
    let cursor = f.cursor();
    f.replay(f.friend, 91, DirectBody::RingOffer(f.offer.clone()))
        .await;
    assert_eq!(f.incoming_since(cursor), 0);
    assert!(!f.host.owns_group_ring(&f.offer.binding.call_id).await);
    drop(internal);
}

#[tokio::test]
async fn a_mute_beats_publication_during_the_claim() {
    let f = fixture().await;
    let _events = f.host.ctx.journal.subscribe_frontend();
    let cursor = f.cursor();
    let peer = hex::encode(f.friend);
    let gate = ParticipantGate::lock(&HostFriends::of(&f.host.ctx), &peer).await;
    let mut mute = std::pin::pin!(f.host.mute_caller_temp(peer, 60_000));
    assert!(futures::poll!(&mut mute).is_pending());

    let mut offer = std::pin::pin!(f.replay(f.friend, 92, DirectBody::RingOffer(f.offer.clone())));
    let owner = hex::encode(f.owner);
    let db = f.host.ctx.db.current().unwrap();
    let claimed = async {
        loop {
            let owner = owner.clone();
            if db
                .call(move |conn| rekindle_db::repo::group_ring::next_prune(conn, &owner, 60_000))
                .await
                .unwrap()
                .is_some()
            {
                break;
            }
            tokio::task::yield_now().await;
        }
    };
    tokio::select! {
        () = &mut offer => panic!("the offer reached publication before taking the peer gate"),
        result = tokio::time::timeout(Duration::from_secs(3), claimed) => result.unwrap(),
    }
    drop(gate);
    mute.await;
    offer.await;
    assert_eq!(f.incoming_since(cursor), 0);
    assert!(!f.host.owns_group_ring(&f.offer.binding.call_id).await);
}

#[tokio::test]
async fn the_expiry_cap_uses_the_persisted_arrival_time() {
    let f = fixture().await;
    let _events = f.host.ctx.journal.subscribe_frontend();
    let cursor = f.cursor();
    let body = DirectBody::RingOffer(f.offer.clone());
    use super::super::direct_tests::pending_at;
    let arrival = f.offer.binding.expires_at_ms - 60_001;
    let host = HostFriends::of(&f.host.ctx);
    pending_at(&f.host, f.owner, f.friend, 95, &body, arrival).await;
    super::direct::replay_unprocessed(&host).await;
    assert_eq!(f.incoming_since(cursor), 0);
    pending_at(&f.host, f.owner, f.friend, 96, &body, arrival + 1).await;
    super::direct::replay_unprocessed(&host).await;
    assert_eq!(f.incoming_since(cursor), 1);
}

#[tokio::test]
async fn held_end_rolls_back_every_leg_and_never_restores_an_ended_call() {
    let f = fixture().await;
    let other: [u8; 32] = hex::decode("c".repeat(64)).unwrap().try_into().unwrap();
    super::befriend(&f.host, f.owner, other).await;
    let id = f
        .host
        .start_group_ring(
            GROUP,
            vec![hex::encode(f.friend), hex::encode(other)],
            false,
        )
        .await
        .unwrap();
    let original = work(&f).await;
    assert_eq!(original.len(), 2);
    assert!(original
        .iter()
        .all(|body| matches!(body, DirectBody::RingOffer(_))));
    let db = f.host.ctx.db.current().unwrap();
    db.call(|conn| rekindle_db::test_support::group_ring::reject_second_cancel(conn))
        .await
        .unwrap();

    assert!(f.host.end_group_ring(&id, false).await.is_err());
    assert_eq!(work(&f).await, original);
    assert_eq!(
        f.host
            .group_call_snapshot(Some(&id), None)
            .await
            .unwrap()
            .control,
        Some(GroupCallControl::Cancel)
    );

    db.call(|conn| rekindle_db::test_support::group_ring::clear_cancel_rejection(conn))
        .await
        .unwrap();
    drop(db);
    f.host.end_group_ring(&id, false).await.unwrap();
    assert!(!f.host.owns_group_ring(&id).await);
    let cancel_recipients: std::collections::HashSet<_> = work(&f)
        .await
        .into_iter()
        .map(|body| match body {
            DirectBody::RingCancel(cancel) => cancel.binding.recipient,
            _ => panic!("End must remove all ring offers"),
        })
        .collect();
    assert_eq!(
        cancel_recipients,
        [hex::encode(f.friend), hex::encode(other)].into()
    );
    let DirectBody::RingOffer(offer) = &original[0] else {
        unreachable!()
    };
    let sender = hex::decode(&offer.binding.recipient)
        .unwrap()
        .try_into()
        .unwrap();
    let cursor = f.cursor();
    f.replay(
        sender,
        94,
        DirectBody::RingAck(super::RingAck {
            offer_seq: offer.binding.seq,
            binding: offer.binding.clone(),
        }),
    )
    .await;
    assert!(!f.host.replay(cursor).into_iter().any(|frame| matches!(
        frame, super::StreamFrame::Event(e) if matches!(e.event, super::SubscriptionEvent::Call(super::CallEvent::GroupRingConfirmed { .. }))
    )));

    // Simulate a stale leg beside the committed cancellation work.
    let owner = hex::encode(f.owner);
    let stale = rekindle_db::repo::group_ring::suppressed::SuppressedRing {
        call: id.clone(),
        group: offer.binding.group_id,
        nonce: offer.binding.call_nonce,
        kind: offer.kind,
        selection: serde_json::to_string(&offer.invitees).unwrap(),
        roster_digest: crate::host::adapters::calls::roster_digest(&offer.roster),
        expires: offer.binding.expires_at_ms,
    };
    f.host
        .ctx
        .db
        .current()
        .unwrap()
        .call(move |conn| {
            let tx = conn.transaction()?;
            rekindle_db::repo::group_ring::suppressed::insert(&tx, &owner, &stale, &[0])?;
            tx.commit()
        })
        .await
        .unwrap();

    restart(&f.host, f.owner).await;
    assert!(f.host.group_call_snapshot(Some(&id), None).await.is_none());
}

#[tokio::test]
async fn suppressed_legs_survive_unlock_and_keep_the_shared_deadline() {
    let f = fixture().await;
    let other = "c".repeat(64);
    let id = f
        .host
        .start_group_ring(GROUP, vec![other], false)
        .await
        .unwrap();
    let before = f.host.group_ring_status(Some(&id), None).await.unwrap();
    assert_eq!(work(&f).await.len(), 0);
    restart(&f.host, f.owner).await;
    assert_eq!(
        f.host.group_ring_status(Some(&id), None).await,
        Some(before)
    );
}

#[tokio::test]
async fn authored_cancel_uses_the_restored_call_snapshot() {
    use rekindle_types::dto::skin_action::{Capability, SkinAction};
    use rekindle_types::dto::skin_run::{CallOp, ShellOp, SkinPressed, SkinRun, SkinSelection};
    use rekindle_types::subscription_events::{StreamFrame, SubscriptionEvent, SystemEvent};

    let f = fixture().await;
    let id = f
        .host
        .start_group_ring(GROUP, vec!["c".repeat(64)], false)
        .await
        .unwrap();
    let RingFixture {
        _dir: dir,
        host,
        owner,
        ..
    } = f;
    host.shutdown().await.unwrap();
    drop(host);
    let host = crate::host::direct_tests::started(&dir).await;
    let unlock = host
        .call(
            Caller::shell(),
            IpcRequest::from(rekindle_ipc::protocol::identity::Unlock {
                identity: hex::encode(owner),
                proof: rekindle_types::unlock::UnlockProof::Passphrase(
                    rekindle_test_fixtures::PASSPHRASE.into(),
                ),
            }),
        )
        .await;
    assert!(matches!(unlock, IpcResponse::Ok { .. }));
    assert_eq!(
        host.group_call_snapshot(Some(&id), None)
            .await
            .unwrap()
            .control,
        Some(GroupCallControl::Cancel)
    );

    let group_id = hex::encode(GROUP);
    let window = format!("chat-g{group_id}");
    let mut events = host.ctx.journal.subscribe_frontend();
    host.skin_window_opened(
        &window,
        None,
        Some(SkinSelection::Group {
            group_id: group_id.clone(),
        }),
    );
    tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(StreamFrame::Event(frame)) = events.next().await {
            if let SubscriptionEvent::System(SystemEvent::SkinSignals { window: label, set }) =
                frame.event
            {
                if label == window {
                    assert!(set.can.contains(&Capability::CancelVoiceChat));
                    assert!(set.cannot.contains(&Capability::HostVoiceChat));
                    return;
                }
            }
        }
        panic!("the group had no skin capability set");
    })
    .await
    .unwrap();

    let cancel = skin::RunAction::press(
        window,
        "ChatButtonCancelCall".into(),
        SkinAction::CancelVoiceChat,
    );
    let response = host.call(Caller::shell(), cancel.into()).await;
    assert_eq!(
        rekindle_ipc::protocol::read::<skin::RunAction>(response).ok(),
        Some(SkinPressed::Run(SkinRun::Shell(ShellOp::Call(
            CallOp::LeaveGroup {
                group_id,
                call_id: id
            }
        )))),
        "the authored cancel is the shell's to run"
    );
}
