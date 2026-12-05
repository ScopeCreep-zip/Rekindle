//! DATAGRAM_REQUEST handler — rate-limited inbound request delivery.

use bytes::Bytes;

use crate::v4::codec::datagram::request as codec;
use crate::v4::handlers::channel::pending_requests::PendingRequestTracker;
use crate::v4::handlers::HandlerError;
use crate::v4::router::{ConnectionInfo, FrameRouter};
use crate::v4::wire::outbound::OutboundFrame;

pub fn handle(
    pending_requests: &mut PendingRequestTracker,
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
    outbound: &mut Vec<OutboundFrame>,
    payload: &Bytes,
) -> Result<(), HandlerError> {
    let req = codec::decode(payload)?;

    // A sender may only emit at or below the clearance its session agreed:
    // a peer cannot raise a request above what its admission granted.
    if req.sender_clearance > info.clearance {
        return Err(HandlerError::ClearanceInsufficient);
    }

    // The instant the request is taken at: its place and its reply time
    // are both counted from it.
    let now = crate::v4::clock::now();
    if pending_requests.is_full(now) {
        return Err(HandlerError::PendingRequestsExhausted);
    }

    // Delivered first: a request the application refuses is neither
    // tracked nor acknowledged, and the peer is told (CHANNEL_NACK).
    // The application's payload is a view of the frame's buffer.
    router.on_request(info, req.message_id, req.sender_clearance, payload.slice_ref(req.application_payload))?;
    pending_requests.register(now, req.message_id, req.reply_timeout_ms);

    outbound.push(OutboundFrame::ack(req.message_id));

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v4::dispatch::test_helpers::make_test_connection_info;
    use crate::fixture::MockRouter;
    use crate::v4::wire::clearance::Clearance;

    fn request(sender_clearance: Clearance) -> Bytes {
        let request = codec::DatagramRequestPayload {
            message_id: uuid::Uuid::from_u128(7),
            reply_timeout_ms: 1000,
            sender_clearance,
            application_payload: b"ask",
            conditions: &[],
        };
        let mut buf = Vec::new();
        codec::encode(&request, &mut buf).expect("a small request encodes");
        buf.into()
    }

    #[test]
    fn a_request_above_the_sessions_clearance_is_refused_undelivered() {
        let router = MockRouter::new();
        let info = make_test_connection_info(); // Internal
        let mut pending = PendingRequestTracker::new(4);
        let mut outbound = Vec::new();
        let result = handle(
            &mut pending, &*router, &info, &mut outbound, &request(Clearance::Confidential),
        );
        assert!(matches!(result, Err(HandlerError::ClearanceInsufficient)), "{result:?}");
        assert!(router.requests.lock().is_empty());
        assert!(outbound.is_empty());
    }

    #[test]
    fn a_request_at_or_below_the_sessions_clearance_is_delivered() {
        for clearance in [Clearance::Internal, Clearance::Public] {
            let router = MockRouter::new();
            let info = make_test_connection_info();
            let mut pending = PendingRequestTracker::new(4);
            let mut outbound = Vec::new();
            handle(&mut pending, &*router, &info, &mut outbound, &request(clearance)).unwrap();
            let delivered = router.requests.lock();
            assert_eq!(delivered.len(), 1);
            assert_eq!(delivered[0].sender_clearance, clearance);
            assert_eq!(delivered[0].payload, &b"ask"[..]);
            assert_eq!(outbound.len(), 1);
        }
    }
}
