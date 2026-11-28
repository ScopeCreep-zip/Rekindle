//! The Host serves and journals local voice status over the production pool.

use std::time::Duration;

use rekindle_ipc::protocol::IpcRequest;
use rekindle_types::audio::VoiceStatusNotice;
use rekindle_types::dto::voice::{VoiceDevices, VoiceEndState, VoiceStatus};
use rekindle_types::subscription_events::{SubscriptionEvent, VoiceEvent, VoiceScope};

use crate::community_voice::{join, voice_channel};
use crate::harness::{eventually, Community, SimNode};

async fn status(node: &SimNode) -> VoiceStatus {
    serde_json::from_value(node.ok(IpcRequest::VoiceStatus).await).expect("voice status")
}

fn standing_status(node: &SimNode) -> rekindle_types::subscription_events::Sequenced {
    let mut status = node.host.standing().into_iter().filter(|frame| {
        matches!(
            frame.event,
            SubscriptionEvent::Voice(VoiceEvent::StatusChanged { .. })
        )
    });
    let current = status.next();
    assert!(
        current.is_some(),
        "a late subscriber gets a standing voice status"
    );
    assert!(
        status.next().is_none(),
        "a late subscriber gets only the current status"
    );
    current.unwrap()
}

fn assert_snapshot(node: &SimNode, expected: &VoiceStatus) {
    let event = standing_status(node).event;
    assert!(
        matches!(&event, SubscriptionEvent::Voice(VoiceEvent::StatusChanged { status })
            if status.as_ref() == expected),
        "the journal carries the returned voice status: {event:?}"
    );
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn voice_status_tracks_the_held_session_and_journals_the_latest_snapshot() {
    let community = Community::create(1, 5413).await;
    let channel = voice_channel(&community).await;
    let node = &community.nodes[0];

    let idle = status(node).await;
    assert_eq!(idle.session, None);
    assert_eq!(idle.notice, VoiceStatusNotice::Idle.notice());
    assert_eq!(idle.input, VoiceEndState::Idle);

    node.ok(join(&community.anchor, &channel)).await;
    let joined = status(node).await;
    assert_eq!(
        joined.session,
        Some(VoiceScope::Community {
            community: community.anchor.clone(),
            channel,
        })
    );
    assert!(joined.start_refusal.is_some());
    assert_eq!(joined.notice, VoiceStatusNotice::Connected.notice());
    assert_eq!(
        (&joined.input, &joined.output),
        (&VoiceEndState::Headless, &VoiceEndState::Headless)
    );
    assert_snapshot(node, &joined);

    node.ok(IpcRequest::VoiceSetMute { muted: true }).await;
    node.ok(IpcRequest::VoiceSetDeafen { deafened: true }).await;
    let changed = status(node).await;
    assert!(changed.muted && changed.deafened);
    assert_snapshot(node, &changed);

    node.ok(IpcRequest::VoiceLeave).await;
    assert_eq!(status(node).await, idle);
    assert_snapshot(node, &idle);
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn voice_devices_are_served_and_device_choices_are_saved_by_the_host() {
    let community = Community::create(1, 5419).await;
    let channel = voice_channel(&community).await;
    let node = &community.nodes[0];
    let devices: VoiceDevices =
        serde_json::from_value(node.ok(IpcRequest::VoiceDevices).await).unwrap();
    assert!(devices.input_devices.is_empty() && devices.output_devices.is_empty());
    assert!(
        eventually(&community.sim, Duration::from_secs(8), || async {
            node.host.standing().into_iter().any(|frame| {
                matches!(frame.event,
                SubscriptionEvent::Voice(VoiceEvent::DevicesChanged { devices: published })
                    if published == devices)
            })
        })
        .await,
        "the Host announces the configured device inventory"
    );
    node.ok(join(&community.anchor, &channel)).await;
    let held = status(node).await;
    let before = standing_status(node).cursor.seq;
    let selected = Some(String::from("usb-microphone"));
    let response = node
        .ok(IpcRequest::VoiceSetDevices {
            input: selected.clone(),
            output: None,
        })
        .await;
    assert_eq!(response["inputDevice"], "usb-microphone");
    let owner = node.public_key.clone().expect("unlocked owner");
    let db = node.db.current().expect("identity database");
    let saved = db
        .call(move |conn| rekindle_db::repo::preferences::load(conn, &owner))
        .await
        .unwrap();
    assert_eq!(
        saved.input_device, selected,
        "the Host persists the preference"
    );
    assert_eq!(saved.output_device, None);
    assert_eq!(
        status(node).await,
        held,
        "device changes keep the voice session"
    );
    assert!(
        standing_status(node).cursor.seq > before,
        "the live endpoints were reopened"
    );
}
