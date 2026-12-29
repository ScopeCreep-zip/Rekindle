use super::{ConversationRef, HybridTime, TimeScope};

fn at(wall_ms: u64, tick: u32) -> HybridTime {
    HybridTime { wall_ms, tick }
}

#[test]
fn the_wall_clock_is_compared_before_the_tick() {
    assert!(at(2, 0) > at(1, 9));
    assert!(at(1, 2) > at(1, 1));
}

#[test]
fn next_is_always_later() {
    for time in [at(0, 0), at(7, 3), at(7, u32::MAX)] {
        assert!(time.next() > time, "{time:?}");
    }
    assert_eq!(at(7, u32::MAX).next(), at(8, 0));
}

#[test]
fn the_channels_and_threads_of_a_community_share_one_scope() {
    let channel = ConversationRef::channel("c", "ch");
    let thread = ConversationRef::thread("c", "t");
    assert_eq!(TimeScope::from(&channel), TimeScope::from(&thread));
}
