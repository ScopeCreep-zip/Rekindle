use super::*;

#[test]
fn backoff_doubles_from_two_seconds_to_a_minute() {
    assert_eq!(backoff(0), Duration::from_secs(2));
    assert_eq!(backoff(1), Duration::from_secs(4));
    assert_eq!(backoff(4), Duration::from_secs(32));
    assert_eq!(backoff(5), Duration::from_secs(60));
    assert_eq!(backoff(30), Duration::from_secs(60));
}

#[tokio::test(start_paused = true)]
async fn restoring_a_budget_preserves_attempts_and_expiry() {
    let budget = WriteBudget::new();
    assert!(budget.start_attempt());
    tokio::time::advance(Duration::from_secs(10)).await;

    let saved = budget.save(1_000);
    assert_eq!(saved.attempts_left, 3);
    let restored = WriteBudget::restore(saved, 2_000);
    assert!(restored.deadline <= Instant::now() + Duration::from_secs(49));
    for _ in 0..3 {
        assert!(restored.start_attempt());
    }
    assert!(!restored.start_attempt());
    let expired = UnsentBudget {
        expires_unix_ms: 0,
        ..saved
    };
    assert!(WriteBudget::restore(expired, 2_000).expired());
}
