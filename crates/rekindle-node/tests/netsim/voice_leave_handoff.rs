//! A voice leave's mesh copy is awaited under its bound (defect 100): the
//! quit's teardown closes the scope a spawned fan-out runs in, so the
//! leave hands its copy to Veilid itself, and a hung first hop is cut at
//! `VOICE_LEAVE_HANDOFF` rather than holding the quit. A cut send is not
//! retried, and nothing of it is delivered once the route heals.

use std::time::Duration;

use rekindle_codec::community::envelope::{CommunityEnvelope, ControlPayload};
use rekindle_netsim::Fault;
use rekindle_types::config::VOICE_LEAVE_HANDOFF;
use rekindle_types::subscription_events::{SubscriptionEvent, VoiceEvent, VoiceScope};

use crate::harness::{eventually, Community};

fn leave(channel: &str) -> CommunityEnvelope {
    CommunityEnvelope::control(ControlPayload::VoiceLeave {
        channel_id: channel.into(),
    })
}

fn left(channel: &'static str) -> impl Fn(&SubscriptionEvent) -> bool {
    move |event| {
        matches!(
            event,
            SubscriptionEvent::Voice(VoiceEvent::Left {
                scope: VoiceScope::Community { channel: c, .. },
                ..
            }) if c == channel
        )
    }
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_hung_leave_is_cut_at_its_bound_and_never_delivered_late() {
    let community = Community::of(2, 211).await;
    tokio::time::sleep(Duration::from_secs(60)).await;
    let observer = community.nodes[1].events().await;
    let gov = community.nodes[0].host.governance();

    // Healthy: handed off to the observer within the bound, and read.
    let handed_off = tokio::time::timeout(
        VOICE_LEAVE_HANDOFF,
        gov.send_to_mesh_awaited(&community.anchor, &leave("healthy")),
    )
    .await
    .expect("handed off within the bound")
    .expect("signed");
    assert!(handed_off >= 1, "handed off to {handed_off} peers");
    assert!(
        eventually(&community.sim, Duration::from_secs(60), || async {
            observer.any(left("healthy"))
        })
        .await,
        "the observer reads the leave"
    );

    // Every app message to the observer's routes is stuck before its
    // first hop: the hand-off is cut at the bound, nothing handed off.
    community.sim.fault(Fault::SendHangs {
        node: 1,
        hangs: true,
    });
    let started = tokio::time::Instant::now();
    let cut = tokio::time::timeout(
        VOICE_LEAVE_HANDOFF,
        gov.send_to_mesh_awaited(&community.anchor, &leave("hung")),
    )
    .await;
    assert!(cut.is_err(), "the hung hand-off is cut: {cut:?}");
    assert_eq!(started.elapsed(), VOICE_LEAVE_HANDOFF);

    // Healed: the cut send is not retried and arrives nowhere late.
    community.sim.fault(Fault::SendHangs {
        node: 1,
        hangs: false,
    });
    tokio::time::sleep(Duration::from_secs(120)).await;
    assert!(
        !observer.any(left("hung")),
        "a cut leave was delivered after the heal"
    );
}
