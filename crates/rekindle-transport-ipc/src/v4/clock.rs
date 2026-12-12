//! Time, in one place.
//!
//! An [`Instant`] is a point in monotonic time held as a count of
//! nanoseconds: a plain number, so any instant can be written down,
//! compared and computed with, and none has to be obtained from a clock.
//! Its absolute value means nothing; the [`Duration`] between two of them
//! does.
//!
//! Everything in this crate that decides on time takes the instant as an
//! argument and reads no clock: what it decides is a function of its
//! inputs, and a test of it names the instants and checks the exact
//! outcome. The tasks and threads that run a connection are where the
//! crate meets the clock, and they read it through [`now`] and nothing
//! else.
//!
//! Calendar time is a different thing with a different type
//! ([`WallTime`], read by [`wall_now`]): it labels what leaves the
//! process and is never subtracted.

use std::ops::Add;
use std::sync::OnceLock;
use std::time::Duration;

/// The resolution below which a timer is not worth setting.
pub(crate) const GRANULARITY: Duration = Duration::from_millis(1);

/// A point in monotonic time, in nanoseconds. Totally ordered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Instant {
    ns: u64,
}

impl Instant {
    /// The instant at `ns` nanoseconds.
    #[must_use]
    pub const fn from_nanos(ns: u64) -> Self {
        Self { ns }
    }

    /// The instant's nanosecond count.
    #[must_use]
    pub const fn as_nanos(self) -> u64 {
        self.ns
    }

    /// How long after `earlier` this instant is; zero when it is not
    /// after it.
    #[must_use]
    pub const fn saturating_duration_since(self, earlier: Self) -> Duration {
        Duration::from_nanos(self.ns.saturating_sub(earlier.ns))
    }
}

impl Add<Duration> for Instant {
    type Output = Self;

    /// The instant `duration` after this one, saturating at the last
    /// instant there is.
    fn add(self, duration: Duration) -> Self {
        Self { ns: self.ns.saturating_add(u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX)) }
    }
}

/// Where this process's instants are counted from on the system's
/// monotonic clock: fixed at the first use of time.
fn origin() -> std::time::Instant {
    static ORIGIN: OnceLock<std::time::Instant> = OnceLock::new();
    *ORIGIN.get_or_init(std::time::Instant::now)
}

/// The instant it is. Called only where an effect happens: a frame is
/// taken off a lane, a timer fires, a read returns, a setup stage ends.
#[must_use]
pub fn now() -> Instant {
    Instant { ns: u64::try_from(origin().elapsed().as_nanos()).unwrap_or(u64::MAX) }
}

/// How much processor time this process had used at some point, every
/// thread's together, in nanoseconds. Its absolute value means nothing;
/// the [`Duration`] between two readings is the processor time the
/// process used between them. Held beside the wall time that passed, it
/// says whether the process spent that time running or waiting to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CpuTime {
    ns: u64,
}

impl CpuTime {
    /// The reading of `ns` nanoseconds.
    #[must_use]
    pub const fn from_nanos(ns: u64) -> Self {
        Self { ns }
    }

    /// The processor time used since the reading `earlier`; zero when this
    /// one is not after it.
    #[must_use]
    pub const fn saturating_duration_since(self, earlier: Self) -> Duration {
        Duration::from_nanos(self.ns.saturating_sub(earlier.ns))
    }
}

/// The processor time this process has used so far. The crate's one read
/// of the process's CPU clock (`CLOCK_PROCESS_CPUTIME_ID`), which the vDSO
/// does not answer: each call is a `clock_gettime(2)`
/// (`v4::syscalls::SESSION`). Called where a connection's setup starts and
/// ends, and nowhere on a frame's path.
#[must_use]
pub fn process_cpu_now() -> CpuTime {
    let used = rustix::time::clock_gettime(rustix::time::ClockId::ProcessCPUTime);
    let seconds = u64::try_from(used.tv_sec).unwrap_or(0);
    let nanoseconds = u64::try_from(used.tv_nsec).unwrap_or(0);
    CpuTime { ns: seconds.saturating_mul(1_000_000_000).saturating_add(nanoseconds) }
}

/// A point in calendar time, in nanoseconds since the Unix epoch: what a
/// frame or a record carries for a reader on another machine. It is not
/// monotonic and nothing is decided on the difference of two of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WallTime {
    ns: u64,
}

impl WallTime {
    /// The time `ns` nanoseconds after the Unix epoch.
    #[must_use]
    pub const fn from_nanos(ns: u64) -> Self {
        Self { ns }
    }

    /// Nanoseconds since the Unix epoch, as the wire carries them.
    #[must_use]
    pub const fn as_nanos(self) -> u64 {
        self.ns
    }
}

impl From<WallTime> for std::time::SystemTime {
    fn from(time: WallTime) -> Self {
        Self::UNIX_EPOCH + Duration::from_nanos(time.ns)
    }
}

/// The calendar time it is: the epoch itself for a clock set before it,
/// the last nanosecond a `u64` counts (in the year 2554) for one set
/// beyond. The crate's one read of the system's calendar clock.
#[must_use]
pub fn wall_now() -> WallTime {
    let since_epoch = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or(Duration::ZERO);
    WallTime { ns: u64::try_from(since_epoch.as_nanos()).unwrap_or(u64::MAX) }
}

/// `instant` as the runtime's timers take it.
#[must_use]
pub(crate) fn timer_at(instant: Instant) -> tokio::time::Instant {
    tokio::time::Instant::from_std(origin() + Duration::from_nanos(instant.ns))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn instants_are_numbers_with_saturating_arithmetic() {
        let instant = Instant::from_nanos(1_000);
        assert_eq!((instant + SECOND).as_nanos(), 1_000_001_000);
        assert_eq!((instant + SECOND).saturating_duration_since(instant), SECOND);
        assert_eq!(instant.saturating_duration_since(instant + SECOND), Duration::ZERO, "not after it");
        assert_eq!(Instant::from_nanos(u64::MAX) + SECOND, Instant::from_nanos(u64::MAX));
        assert_eq!(Instant::from_nanos(0) + Duration::MAX, Instant::from_nanos(u64::MAX));
        assert!(Instant::from_nanos(0) < instant && instant < instant + SECOND);
    }

    #[test]
    fn the_clock_does_not_run_backwards() {
        let (first, second) = (now(), now());
        assert!(first <= second);
    }

    /// Work done between two readings is counted in the second, and a
    /// reading is never before the one taken earlier.
    #[test]
    fn the_processor_time_used_grows_with_the_work_done() {
        let before = process_cpu_now();
        let mut hasher = blake3::Hasher::new();
        let block = vec![0x5A_u8; 1 << 16];
        for _ in 0..256 {
            hasher.update(&block);
        }
        std::hint::black_box(hasher.finalize());
        let after = process_cpu_now();
        assert!(after.saturating_duration_since(before) > Duration::ZERO);
        assert_eq!(before.saturating_duration_since(after), Duration::ZERO, "not after it");
        assert_eq!(CpuTime::from_nanos(3_500).saturating_duration_since(CpuTime::from_nanos(1_250)), Duration::from_nanos(2_250));
    }

    #[test]
    fn a_wall_time_is_its_nanoseconds_after_the_epoch() {
        let time = WallTime::from_nanos(1_500_000_000);
        assert_eq!(time.as_nanos(), 1_500_000_000);
        assert_eq!(std::time::SystemTime::from(time), std::time::UNIX_EPOCH + Duration::from_millis(1_500));
    }

    #[test]
    fn a_timer_is_armed_as_far_ahead_as_its_instant_is() {
        let instant = Instant::from_nanos(5_000_000_000);
        assert_eq!(timer_at(instant + SECOND).duration_since(timer_at(instant)), SECOND);
    }
}
