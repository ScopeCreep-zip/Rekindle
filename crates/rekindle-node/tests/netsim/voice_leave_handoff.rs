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

use crate::community::Community;
use crate::harness::eventually;
use crate::voice_leave_member::LeavingMember;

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

/// The production quit leave (`announce_leave`) over a Host's gossip: a
/// member not on the call reads it, handed off within the bound; with the
/// member's routes hung it is cut at exactly the bound, and arrives nowhere
/// once they heal.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn the_quit_leave_reaches_a_member_off_the_call_or_is_cut_at_its_bound() {
    let community = Community::of(2, 212).await;
    tokio::time::sleep(Duration::from_secs(60)).await;
    let observer = community.nodes[1].events().await;
    let gov = community.nodes[0].host.governance();

    let member = LeavingMember::new(gov.clone(), &community.anchor, "quit");
    let started = tokio::time::Instant::now();
    rekindle_voice::session::announce_leave(&member).await;
    assert!(started.elapsed() < VOICE_LEAVE_HANDOFF);
    assert_eq!(*member.steps.lock(), ["session ended"]);
    assert!(
        eventually(&community.sim, Duration::from_secs(60), || async {
            observer.any(left("quit"))
        })
        .await,
        "the observer reads the quit's leave"
    );

    community.sim.fault(Fault::SendHangs {
        node: 1,
        hangs: true,
    });
    let hung = LeavingMember::new(gov, &community.anchor, "quit-hung");
    let started = tokio::time::Instant::now();
    rekindle_voice::session::announce_leave(&hung).await;
    assert_eq!(started.elapsed(), VOICE_LEAVE_HANDOFF);

    community.sim.fault(Fault::SendHangs {
        node: 1,
        hangs: false,
    });
    tokio::time::sleep(Duration::from_secs(120)).await;
    assert!(
        !observer.any(left("quit-hung")),
        "a cut leave was delivered after the heal"
    );
}

/// The Leave button (`leave_voice`): its mesh copy is the ordinary send, a
/// member not on the call reads it, and the session ends after it.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn the_leave_button_reaches_a_member_off_the_call() {
    let community = Community::of(2, 213).await;
    tokio::time::sleep(Duration::from_secs(60)).await;
    let observer = community.nodes[1].events().await;

    let member = LeavingMember::new(
        community.nodes[0].host.governance(),
        &community.anchor,
        "button",
    );
    rekindle_voice::session::leave_voice(&member)
        .await
        .expect("leaves");
    assert_eq!(
        *member.steps.lock(),
        [
            "session ended",
            "devices stopped",
            "session ended",
            "user left"
        ]
    );
    assert!(
        eventually(&community.sim, Duration::from_secs(60), || async {
            observer.any(left("button"))
        })
        .await,
        "the observer reads the button's leave"
    );
}
