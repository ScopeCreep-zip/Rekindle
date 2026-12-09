use std::collections::HashSet;
use std::future::{poll_fn, Future};
use std::pin::pin;
use std::task::Poll;

use super::mocks::{peer_x25519_pub_bytes, seed_call, MockDeps, MockEvent};
use crate::signaling::{
    accept_dm_call, accept_group_call, decline_dm_call, decline_group_call, CallRegistry,
    CallSignalEvent, GroupCallRegistry,
};
use crate::{CallError, CallStatus, GroupCallState, GroupCallStatus};

#[tokio::test]
async fn decline_settles_the_ring_before_peer_send_completes() {
    let deps = MockDeps::new();
    seed_call(&deps, "ring", &"bb".repeat(32), CallStatus::Incoming);
    deps.with(|state| state.send_hangs = true);

    let mut decline = pin!(decline_dm_call(deps.as_ref(), "ring", None));
    assert!(poll_fn(|cx| Poll::Ready(decline.as_mut().poll(cx).is_pending())).await);
    assert!(!deps.registry.contains("ring"));
    assert!(matches!(
        deps.emitted_events().as_slice(),
        [CallSignalEvent::CallEnded { call_id, .. }] if call_id == "ring"
    ));
}

fn seed_incoming_dm(deps: &MockDeps) {
    seed_call(deps, "ring", &"bb".repeat(32), CallStatus::Incoming);
    let mut call = deps.registry.get("ring").unwrap();
    call.peer_x25519_pub = Some(peer_x25519_pub_bytes());
    deps.registry.insert(call);
}

#[tokio::test]
async fn voice_failure_settles_the_ring_before_peer_send_completes() {
    let deps = MockDeps::new();
    seed_incoming_dm(&deps);
    deps.with(|state| {
        state.start_voice_session_result = Err(CallError::Session("test startup failure".into()));
        state.send_hangs = true;
    });

    let mut accept = pin!(accept_dm_call(deps.as_ref(), "ring"));
    assert!(poll_fn(|cx| Poll::Ready(accept.as_mut().poll(cx).is_pending())).await);
    assert!(!deps.registry.contains("ring"));
    assert!(matches!(
        deps.emitted_events().as_slice(),
        [CallSignalEvent::CallEnded { call_id, .. }] if call_id == "ring"
    ));
}

fn seed_incoming_group(deps: &MockDeps) {
    deps.group_registry.insert(GroupCallState {
        call_id: "ring".into(),
        initiator_pubkey: "bb".repeat(32),
        kind: 0,
        participants: vec![],
        accepted: HashSet::new(),
        our_x25519_secret: None,
        call_key: None,
        status: GroupCallStatus::Incoming,
        group_id: None,
    });
}

#[tokio::test]
async fn group_decline_settles_the_ring_before_peer_send_completes() {
    let deps = MockDeps::new();
    seed_incoming_group(&deps);
    deps.with(|state| state.send_hangs = true);

    let mut decline = pin!(decline_group_call(deps.as_ref(), "ring", None));
    assert!(poll_fn(|cx| Poll::Ready(decline.as_mut().poll(cx).is_pending())).await);
    assert!(!deps.group_registry.contains("ring"));
    assert!(matches!(
        deps.emitted_events().as_slice(),
        [CallSignalEvent::GroupCallEnded { call_id, .. }] if call_id == "ring"
    ));
}

#[tokio::test]
async fn group_accept_settles_the_ring_before_peer_send_completes() {
    let deps = MockDeps::new();
    seed_incoming_group(&deps);
    deps.with(|state| state.send_hangs = true);

    let mut accept = pin!(accept_group_call(deps.as_ref(), "ring"));
    assert!(poll_fn(|cx| Poll::Ready(accept.as_mut().poll(cx).is_pending())).await);
    assert_eq!(
        deps.group_registry.snapshot("ring").unwrap().status,
        GroupCallStatus::Active
    );
    assert!(matches!(
        deps.emitted_events().as_slice(),
        [CallSignalEvent::GroupCallConnected { call_id, .. }] if call_id == "ring"
    ));
}

#[tokio::test]
async fn accepting_a_dm_call_claims_focus_before_peer_send_completes() {
    let deps = MockDeps::new();
    seed_incoming_dm(&deps);
    deps.with(|state| state.send_hangs = true);

    let mut accept = pin!(accept_dm_call(deps.as_ref(), "ring"));
    assert!(poll_fn(|cx| Poll::Ready(accept.as_mut().poll(cx).is_pending())).await);
    assert!(deps.call_log().contains(&MockEvent::FollowAcceptedCall));
}
