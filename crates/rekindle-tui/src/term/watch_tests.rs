use std::time::Duration;

use super::{Signal, Watch, GATHER_FOR, QUIET_AFTER};

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

#[test]
fn an_idle_watch_owes_no_wake() {
    let mut watch = Watch::new(ms(0));
    assert_eq!(watch.wake(), None);
    assert!(!watch.due(ms(3_600_000)), "an hour of nothing asks nothing");
    assert_eq!(watch.wake(), None);
}

#[test]
fn a_burst_is_one_question() {
    let mut watch = Watch::new(ms(0));
    watch.on(Signal::Reported, ms(1_000));
    for late in [1_010, 1_050, 1_099] {
        watch.on(Signal::Reported, ms(late));
        watch.on(Signal::FocusBack, ms(late));
    }
    // The window opened at the first signal and was not pushed back.
    assert_eq!(watch.wake(), Some(ms(1_000) + GATHER_FOR));
    assert!(!watch.due(ms(1_099)));
    assert!(watch.due(ms(1_100)));
    assert!(!watch.due(ms(1_101)), "asked once");
    assert_eq!(watch.wake(), None);
}

#[test]
fn input_asks_only_after_quiet() {
    let mut watch = Watch::new(ms(0));
    watch.on(Signal::Input, ms(500));
    assert_eq!(watch.wake(), None, "typing in a busy session asks nothing");
    let short = ms(499) + QUIET_AFTER;
    watch.on(Signal::Input, short);
    assert_eq!(watch.wake(), None, "one millisecond short of quiet");
    watch.on(Signal::Input, short + QUIET_AFTER);
    assert_eq!(watch.wake(), Some(short + QUIET_AFTER + GATHER_FOR));
}

#[test]
fn a_clock_that_stands_still_changes_nothing() {
    let mut watch = Watch::new(ms(10));
    watch.on(Signal::FocusBack, ms(10));
    assert!(!watch.due(ms(10)));
    assert!(watch.due(ms(10) + GATHER_FOR));
}
