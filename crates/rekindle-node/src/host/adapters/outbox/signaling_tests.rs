use super::{trace_attempt, DmTypeId};
use crate::host::direct_call_tests::{capture, Captured};

#[test]
fn logs_only_categories() {
    let captured = Captured::default();
    let _capture = capture(&captured);
    trace_attempt(DmTypeId::RingOffer, 1, "received", 12);
    trace_attempt(DmTypeId::RingCancel, 0, "unanswered", 21);
    let guard = captured.0.lock();
    let lines = std::str::from_utf8(&guard).unwrap();
    assert!(lines.contains("operation=RingOffer"));
    assert!(lines.contains("operation=RingCancel"));
    assert!(lines.contains("elapsed_ms=12"));
    assert!(lines.contains("leg_ordinal=1"));
    assert!(lines.contains("outcome=\"unanswered\""));
    for field in [
        "peer=",
        "call_id=",
        "group_id=",
        "route=",
        "error=",
        "payload=",
    ] {
        assert!(!lines.contains(field), "unexpected field {field}");
    }
}
