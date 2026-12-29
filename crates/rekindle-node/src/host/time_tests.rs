use std::sync::atomic::{AtomicU64, Ordering};

use super::*;

const NOON: u64 = 1_800_000_000_000;

struct Wall(AtomicU64);

impl Clock for Wall {
    fn now_ms(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// The authority of a run over the root in `state`.
fn run_in(state: &std::path::Path, now_ms: u64) -> (Arc<Wall>, TimeAuthority) {
    let wall = Arc::new(Wall(AtomicU64::new(now_ms)));
    let path = state.join("host-epoch");
    let time = TimeAuthority::of_root(Arc::clone(&wall) as Arc<dyn Clock>, path).unwrap();
    (wall, time)
}

/// The authority of a new root, for what does not begin the node's own epochs.
fn authority(now_ms: u64) -> (Arc<Wall>, TimeAuthority) {
    run_in(tempfile::tempdir().unwrap().path(), now_ms)
}

fn at(wall_ms: u64, tick: u32) -> HybridTime {
    HybridTime { wall_ms, tick }
}

/// A floor from before any epoch began.
fn floor(time: HybridTime) -> Floor {
    Floor { time, epoch: None }
}

fn received(time: HybridTime) -> ReceivedTime {
    ReceivedTime::of_verified(time)
}

fn community(id: &str) -> TimeScope {
    TimeScope::Community(id.to_owned())
}

#[test]
fn an_answer_sorts_after_its_question_though_our_clock_is_slow() {
    let (_, ann) = authority(NOON);
    let (_, bea) = authority(NOON - 60_000);
    let scope = community("c");
    let question = ann.stamp(&scope);
    assert_eq!(
        bea.observe(&scope, received(question)),
        Placed::AsWritten(question)
    );
    assert!(bea.stamp(&scope) > question);
}

#[test]
fn times_only_rise_when_the_wall_clock_goes_back() {
    let (wall, time) = authority(NOON);
    let scope = community("c");
    let mut previous = time.stamp(&scope);
    for now in [NOON, NOON - 5_000, NOON + 1, NOON - 1] {
        wall.0.store(now, Ordering::SeqCst);
        let stamped = time.stamp(&scope);
        assert!(stamped > previous, "{stamped:?} at {now}");
        previous = stamped;
    }
}

#[test]
fn a_restart_with_the_clock_set_back_still_moves_on() {
    let (_, before) = authority(NOON);
    let scope = community("c");
    let last = before.stamp(&scope);
    let (_, after) = authority(NOON - 3_600_000);
    after.resume([(scope.clone(), floor(last))]);
    assert!(after.stamp(&scope) > last);
}

/// No two epochs overlap: the first time of one is after the last of the one
/// before, also when the clock was set back over a restart.
#[test]
fn an_epoch_begins_after_all_of_the_one_before() {
    let (_, before) = authority(NOON);
    let scope = community("c");
    let first = before.begin_epoch(&scope);
    let last = before.stamp(&scope);
    assert!(last > first.time);

    let (_, after) = authority(NOON - 3_600_000);
    after.resume([(
        scope.clone(),
        Floor {
            time: last,
            epoch: Some(first.epoch),
        },
    )]);
    let second = after.begin_epoch(&scope);
    assert!(second.epoch > first.epoch);
    assert!(second.time > last);
    assert!(after.begin_epoch(&scope).epoch > second.epoch);
}

/// An epoch is a time too, so it must not link two communities either.
#[test]
fn an_epoch_begun_in_one_community_leaves_no_trace_in_another() {
    let (_, time) = authority(NOON);
    let _ = time.observe(&community("a"), received(at(NOON + 240_000, 0)));
    assert!(time.begin_epoch(&community("a")).epoch > Epoch::restored(NOON));
    let other = time.begin_epoch(&community("b"));
    assert_eq!(other.epoch, Epoch::restored(NOON));
    assert_eq!(other.time, at(NOON, 0));
}

#[test]
fn a_message_from_far_ahead_goes_where_it_arrived() {
    let (_, time) = authority(NOON);
    let scope = community("c");
    let limit = u64::try_from(MAX_AHEAD.as_millis()).unwrap();
    let edge = at(NOON + limit, 0);
    assert_eq!(
        time.observe(&community("edge"), received(edge)),
        Placed::AsWritten(edge)
    );

    let placed = time.observe(&scope, received(at(NOON + limit + 1, 0)));
    assert_eq!(placed, Placed::OnArrival(at(NOON, 0)));
    assert_eq!(time.stamp(&scope), at(NOON, 1), "we still write near now");
    assert_eq!(
        time.observe(&scope, received(at(u64::MAX, u32::MAX))),
        Placed::OnArrival(at(NOON, 2))
    );
}

/// The link between a person's names in two communities.
#[test]
fn a_time_pushed_in_one_community_leaves_no_trace_in_another() {
    let (_, time) = authority(NOON);
    let pushed = at(NOON + 240_000, 77);
    let _ = time.observe(&community("a"), received(pushed));
    assert!(time.stamp(&community("a")) > pushed);
    assert_eq!(time.stamp(&community("b")), at(NOON, 0));
}

/// The Host's own epochs rise through a lock, when no store is open.
#[test]
fn an_epoch_begun_while_locked_is_later_than_the_one_before_the_lock() {
    let dir = tempfile::tempdir().unwrap();
    let (wall, time) = run_in(dir.path(), NOON);
    let unlocked = time.begin_host_epoch().unwrap();
    time.forget();
    wall.0.store(NOON - 5_000, Ordering::SeqCst);
    let locked = time.begin_host_epoch().unwrap();
    assert!(locked.epoch > unlocked.epoch);
}

/// The node was killed right after an epoch began and the clock was set back
/// an hour. No vault was opened in either run, so only the root's file knows.
#[test]
fn the_nodes_own_epoch_rises_over_a_crash_with_the_clock_set_back() {
    let dir = tempfile::tempdir().unwrap();
    let run = |now_ms: u64| {
        let (_, time) = run_in(dir.path(), now_ms);
        time.begin_host_epoch().unwrap().epoch
    };
    let first = run(NOON);
    let second = run(NOON - 3_600_000);
    assert!(second > first, "{second:?} after {first:?}");
    assert!(run(NOON - 3_600_000) > second);
}

/// Nothing may carry an epoch that is not on disk, so a write that fails is
/// an error and not an epoch. The one it skipped is never given out.
#[test]
fn an_epoch_that_was_not_stored_is_not_given_out() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    std::fs::create_dir(&state).unwrap();
    let (_, time) = run_in(&state, NOON);
    std::fs::remove_dir(&state).unwrap();
    assert!(time.begin_host_epoch().is_err());
    std::fs::create_dir(&state).unwrap();
    let begun = time.begin_host_epoch().unwrap();
    assert!(begun.epoch > Epoch::restored(NOON), "{begun:?}");
}

/// Starting without the last epoch could give one out twice, so a damaged
/// file is an error, never a fresh start.
#[test]
fn a_damaged_host_epoch_refuses_the_root() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("host-epoch");
    std::fs::write(&path, b"not an epoch").unwrap();
    let wall = Arc::new(Wall(AtomicU64::new(NOON)));
    assert!(TimeAuthority::of_root(wall, path).is_err());
}

#[test]
fn locking_drops_every_scope_and_resuming_never_moves_back() {
    let (_, time) = authority(NOON);
    let scope = community("c");
    time.resume([(scope.clone(), floor(at(NOON + 9, 0)))]);
    time.resume([(scope.clone(), floor(at(NOON + 2, 0)))]);
    assert_eq!(time.stamp(&scope), at(NOON + 9, 1));
    time.forget();
    assert_eq!(time.stamp(&scope), at(NOON, 0));
}
