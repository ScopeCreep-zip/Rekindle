use std::sync::atomic::AtomicU64;
use std::time::Duration;

use super::CounterRng;
use crate::{OutboxRetry, SIGNALING_T1};

#[test]
fn retry_uses_equal_jitter() {
    let policy = OutboxRetry::transaction(SIGNALING_T1);
    for (attempt, low, high) in [(1, 250, 500), (2, 500, 1_000), (32, 2_000, 4_000)] {
        assert_eq!(
            policy.delay(attempt, &CounterRng(AtomicU64::new(0))),
            Duration::from_millis(low)
        );
        assert_eq!(
            policy.delay(attempt, &CounterRng(AtomicU64::new(high - low))),
            Duration::from_millis(high)
        );
    }
}
