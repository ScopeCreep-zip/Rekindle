//! Host voice state shared by reads and journal snapshots.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use rekindle_types::audio::VoiceStatusNotice;
use rekindle_types::dto::voice::{VoiceEndState, VoiceStatus};
use rekindle_types::subscription_events::{SubscriptionEvent, VoiceEvent};

use super::requests::start_refusal;
use crate::daemon::dispatch::DaemonContext;

/// The journal keeps one standing voice status for late subscribers.
const STATUS_STATE: &str = "voice.status";

pub(crate) async fn read(ctx: &DaemonContext) -> VoiceStatus {
    let _transition = ctx.voice.transitions.lock().await;
    snapshot(ctx)
}

/// Called under the voice transition lock.
pub(super) fn publish(ctx: &DaemonContext) {
    ctx.journal.publish_state(
        STATUS_STATE,
        SubscriptionEvent::Voice(VoiceEvent::StatusChanged {
            status: Box::new(snapshot(ctx)),
        }),
    );
}

/// Signaling's synchronous flag setters queue a snapshot after any
/// in-flight local transition finishes.
pub(super) fn after_signal(ctx: &Arc<DaemonContext>) {
    let ctx = Arc::clone(ctx);
    ctx.unlock_scope_or_closed()
        .spawn_or_drop("voice status after signaling", async move {
            let _transition = ctx.voice.transitions.lock().await;
            publish(&ctx);
        });
}

fn snapshot(ctx: &DaemonContext) -> VoiceStatus {
    let start_refusal = start_refusal(ctx);
    match ctx.voice.live.lock().as_ref() {
        Some(live) => VoiceStatus {
            session: Some(live.scope.clone()),
            start_refusal,
            muted: live.muted.load(Ordering::Relaxed),
            deafened: live.deafened.load(Ordering::Relaxed),
            input: live.input.clone(),
            output: live.output.clone(),
            notice: VoiceStatusNotice::Connected.notice(),
        },
        None => VoiceStatus {
            session: None,
            start_refusal: None,
            muted: false,
            deafened: false,
            input: VoiceEndState::Idle,
            output: VoiceEndState::Idle,
            notice: VoiceStatusNotice::Idle.notice(),
        },
    }
}
