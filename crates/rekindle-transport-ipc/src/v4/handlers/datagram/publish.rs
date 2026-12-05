//! DATAGRAM_PUBLISH handler — topic-filtered delivery with conditions evaluation.

use bytes::Bytes;

use crate::v4::codec::datagram::publish as codec;
use crate::v4::conditions::evaluator::{evaluate, EvalContext};
use crate::v4::handlers::channel::subscribe::SubscriptionRegistry;
use crate::v4::handlers::HandlerError;
use crate::v4::router::{ConnectionInfo, FrameRouter};
use crate::v4::wire::clearance::Clearance;
use crate::v4::wire::outbound::OutboundFrame;

/// The seconds of the UTC day that have passed at `time`.
fn secs_since_midnight(time: crate::v4::clock::WallTime) -> u32 {
    const NANOS_PER_SEC: u64 = 1_000_000_000;
    const SECS_PER_DAY: u64 = 86_400;
    u32::try_from(time.as_nanos() / NANOS_PER_SEC % SECS_PER_DAY).expect("fewer seconds than a day has fit a u32")
}

pub fn handle(
    subscriptions: &SubscriptionRegistry,
    agreed_clearance: Clearance,
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
    outbound: &mut Vec<OutboundFrame>,
    payload: &Bytes,
) -> Result<(), HandlerError> {
    let publish = codec::decode(payload)?;
    let event = payload.slice_ref(publish.application_payload);

    // A publisher may only emit at or below the clearance its session agreed.
    if publish.sender_clearance > agreed_clearance {
        return Err(HandlerError::ClearanceInsufficient);
    }

    if subscriptions.count() == 0 {
        // Client mode: deliver unconditionally.
        router.on_publish(
            info,
            uuid::Uuid::nil(),
            &publish.topic_hash,
            publish.event_seq,
            event,
        )?;
    } else {
        // Server mode: match against transport-level subscriptions.
        let matching_subs = subscriptions.subscriptions_for_topic(&publish.topic_hash);

        let eval_ctx = EvalContext {
            sender_peer_id: &info.peer_id,
            sender_clearance: agreed_clearance,
            frame_body_len: u32::try_from(payload.len()).unwrap_or(u32::MAX),
            topic_hash: Some(&publish.topic_hash),
            transfer_id: None,
            chunk_index: None,
            wall_clock_secs_since_midnight: secs_since_midnight(crate::v4::clock::wall_now()),
            event_priority: None,
        };

        for sub_id in &matching_subs {
            let conditions = subscriptions.conditions(sub_id);
            let passes = match conditions {
                Some(cond) if !cond.is_empty() => {
                    evaluate(cond, &eval_ctx, 16).unwrap_or(false)
                }
                _ => true,
            };

            if passes {
                router.on_publish(
                    info, *sub_id, &publish.topic_hash,
                    publish.event_seq, event.clone(),
                )?;
            }
        }
    }

    outbound.push(OutboundFrame::ack(publish.message_id));

    Ok(())
}
