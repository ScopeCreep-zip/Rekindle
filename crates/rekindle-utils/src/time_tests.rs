use super::Clock;

struct At(u64);

impl Clock for At {
    fn now_ms(&self) -> u64 {
        self.0
    }
}

#[test]
fn every_unit_is_one_reading_of_the_clock() {
    let clock = At(1_700_000_000_999);
    assert_eq!(clock.now_secs(), 1_700_000_000);
    assert_eq!(clock.now_ms_i64(), 1_700_000_000_999);
    assert_eq!(At(u64::MAX).now_ms_i64(), i64::MAX, "saturates");
}
