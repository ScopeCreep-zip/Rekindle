//! `new_threads`: a thread the merge adds is announced once, from the merged
//! state alone (plan E3.2 S8-E), and a re-merge announces nothing.

use rekindle_governance::fixture::{stamp, thread_by};
use rekindle_governance::state::GovernanceState;
use rekindle_types::id::{ChannelId, PseudonymKey, ThreadId};

use super::new_threads;

fn with_thread() -> GovernanceState {
    let mut state = GovernanceState::default();
    let thread = thread_by(&PseudonymKey([2; 32]), ChannelId([7; 16]));
    state.threads.insert(ThreadId([9; 16]), thread);
    state
}

#[test]
fn a_merged_thread_create_is_announced_once() {
    let next = with_thread();
    let added = new_threads(&GovernanceState::default(), &next);
    assert_eq!(added, Vec::from_iter(next.threads.clone()));
    // The same state merged again adds no thread.
    assert_eq!(new_threads(&next, &next), []);
}

#[test]
fn a_thread_already_known_is_not_announced() {
    let prev = with_thread();
    let mut next = prev.clone();
    next.threads
        .get_mut(&ThreadId([9; 16]))
        .expect("thread")
        .archived = Some(stamp(5));
    assert_eq!(new_threads(&prev, &next), []);
}
