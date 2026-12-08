use super::*;

#[test]
fn write_backoff_grows_caps_and_resets_after_success() {
    let mut history = WriteHistory::default();
    history.record_result(true, &super::super::OsRandom);
    assert!(history.next_attempt.is_none());
    for cap in [250, 500, 1_000, 2_000, 4_000, 8_000, 8_000] {
        history.record_result(true, &super::super::OsRandom);
        let delay = history
            .next_attempt
            .unwrap()
            .saturating_duration_since(Instant::now());
        assert!(delay <= Duration::from_millis(cap));
    }
    history.record_result(false, &super::super::OsRandom);
    history.record_result(true, &super::super::OsRandom);
    assert!(history.next_attempt.is_none());
}
