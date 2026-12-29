use super::*;

#[test]
fn slowmode_check_passes_when_no_slowmode_configured() {
    assert!(slowmode_check(None, 0, 1000).is_ok());
    assert!(slowmode_check(Some(0), 0, 1000).is_ok());
}

#[test]
fn slowmode_check_passes_when_window_elapsed() {
    assert!(slowmode_check(Some(5), 1000, 6001).is_ok());
    assert!(slowmode_check(Some(5), 1000, 6000).is_ok());
}

#[test]
fn slowmode_check_rejects_within_window_with_wait_ms() {
    let err = slowmode_check(Some(5), 1000, 3000).expect_err("within window");
    match err {
        ChannelError::SlowmodeActive { wait_ms } => assert_eq!(wait_ms, 3000),
        other => panic!("expected SlowmodeActive, got {other:?}"),
    }
}

#[test]
fn slowmode_check_saturating_arithmetic_doesnt_panic() {
    // Last send "in the future" (clock skew) — elapsed = 0, must reject.
    assert!(slowmode_check(Some(5), 10_000, 1_000).is_err());
}
