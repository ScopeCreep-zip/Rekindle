//! The node's time authority: the one hybrid logical clock of the
//! application. Every message the node writes is stamped here and every
//! verified message it receives is observed here. Clients are given the time;
//! they do not keep any.
//!
//! Only claiming a data root makes one (`host::claim`), and it can be neither
//! copied nor cloned. The claim holds the root's node lock, so there is one per
//! root, whichever process runs it.
//!
//! What was last seen is kept by [`TimeScope`]. A person has an unlinkable
//! name in each community. With one floor for the whole node, a member of one
//! community could date a message a few minutes ahead and find that same time
//! on a post in another, which would link the two names.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use rekindle_db::host_epoch::{self, HostEpochError};
use rekindle_db::repo::time_floors::Floor;
use rekindle_types::epoch::Epoch;
use rekindle_types::hybrid_time::{HybridTime, ReceivedTime, TimeScope};
use rekindle_utils::Clock;

/// The furthest ahead of our wall clock a received time may be and still move
/// ours. One member with a wrong clock, or a hostile one, must not push every
/// later message into the future.
pub const MAX_AHEAD: Duration = Duration::from_mins(5);

/// Where a received message goes in the order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placed {
    /// At the time its writer gave.
    AsWritten(HybridTime),
    /// The writer's time was more than [`MAX_AHEAD`] ahead, so the message goes
    /// where it arrived.
    OnArrival(HybridTime),
}

impl Placed {
    /// The time to store with the message, whichever it is.
    #[must_use]
    pub const fn time(self) -> HybridTime {
        match self {
            Self::AsWritten(time) | Self::OnArrival(time) => time,
        }
    }
}

/// An epoch that begins, and the time it begins at. Every later time of its
/// scope belongs to it, and every earlier one to an epoch before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use = "an epoch is stored in the transaction of what it begins"]
pub struct Begun {
    pub epoch: Epoch,
    pub time: HybridTime,
}

/// The one clock of the node.
///
/// A time given out is stored with its message, together with the scope's
/// floor, in one transaction (`rekindle_db::repo::time_floors`), and an epoch
/// with what it begins. At unlock [`resume`](Self::resume) reads them back, so
/// neither is given out twice even when the wall clock was set back while the
/// node was off. One whose transaction failed is skipped.
pub struct TimeAuthority {
    wall: Arc<dyn Clock>,
    latest: Mutex<HashMap<TimeScope, Floor>>,
    /// Where the node's own last epoch is stored. Held while one begins, so
    /// two are stored in the order they began.
    host_epoch: Mutex<PathBuf>,
}

impl TimeAuthority {
    /// The authority of a claimed data root, over `wall`: the system's clock,
    /// or a simulated one. It goes on from the epoch stored at `host_epoch`.
    /// Only a claim makes one, so the node lock keeps it the only one of its
    /// root, in this process and beside it.
    ///
    /// # Errors
    /// The stored epoch cannot be read. Starting without it could give one
    /// out twice.
    pub(crate) fn of_root(
        wall: Arc<dyn Clock>,
        host_epoch: PathBuf,
    ) -> Result<Self, HostEpochError> {
        let held = host_epoch::load(&host_epoch)?;
        let floor = Floor {
            time: HybridTime::default(),
            epoch: held,
        };
        Ok(Self {
            wall,
            latest: Mutex::new(HashMap::from([(TimeScope::Host, floor)])),
            host_epoch: Mutex::new(host_epoch),
        })
    }

    /// Begin the node's own next epoch: of a run, an unlock, a lock, or an
    /// event stream that starts again. It is on disk when this returns, so
    /// whatever carries it can be told from anything of an earlier one, also
    /// after a crash and with the clock set back.
    ///
    /// # Errors
    /// It could not be stored, so nothing may carry it. It is skipped.
    pub fn begin_host_epoch(&self) -> Result<Begun, HostEpochError> {
        let path = self.host_epoch.lock();
        let begun = self.begin_epoch(&TimeScope::Host);
        host_epoch::store(&path, begun.epoch)?;
        Ok(begun)
    }

    /// The time of a message written now in `scope`: after everything seen
    /// there, and the wall clock's own time whenever that is later.
    #[must_use = "a time that is not stored with its message can be given out again"]
    pub fn stamp(&self, scope: &TimeScope) -> HybridTime {
        let now_ms = self.wall.now_ms();
        let mut latest = self.latest.lock();
        let held = latest.entry(scope.clone()).or_default();
        held.time = after(held.time, now_ms);
        held.time
    }

    /// Begin the next epoch of `scope`: later than every one before it, at a
    /// time after everything seen there. Store it with
    /// `time_floors::begin_epoch` before anything carries it.
    pub fn begin_epoch(&self, scope: &TimeScope) -> Begun {
        let now_ms = self.wall.now_ms();
        let mut latest = self.latest.lock();
        let held = latest.entry(scope.clone()).or_default();
        let time = after(held.time, now_ms);
        let epoch = Epoch::begin(held.epoch, time.wall_ms);
        *held = Floor {
            time,
            epoch: Some(epoch),
        };
        Begun { epoch, time }
    }

    /// Take in the time of a verified message of `scope`, and say where the
    /// message goes in the order.
    #[must_use = "the message is stored at this time"]
    pub fn observe(&self, scope: &TimeScope, received: ReceivedTime) -> Placed {
        let now_ms = self.wall.now_ms();
        let claimed = received.claimed();
        let ahead = Duration::from_millis(claimed.wall_ms.saturating_sub(now_ms));
        let mut latest = self.latest.lock();
        let held = latest.entry(scope.clone()).or_default();
        if ahead > MAX_AHEAD {
            held.time = after(held.time, now_ms);
            return Placed::OnArrival(held.time);
        }
        held.time = held.time.max(claimed);
        Placed::AsWritten(claimed)
    }

    /// Go on from the floors stored by an earlier run. Nothing moves back.
    pub(crate) fn resume(&self, floors: impl IntoIterator<Item = (TimeScope, Floor)>) {
        let mut latest = self.latest.lock();
        for (scope, floor) in floors {
            let held = latest.entry(scope).or_default();
            held.time = held.time.max(floor.time);
            held.epoch = held.epoch.max(floor.epoch);
        }
    }

    /// Drop every floor that names who we talk to: the vault was locked. The
    /// next unlock [`resume`](Self::resume)s them from storage. The Host's own
    /// floor names nobody and stays, so that an epoch begun while locked is
    /// still later than the one before it.
    pub(crate) fn forget(&self) {
        (self.latest.lock()).retain(|scope, _| matches!(scope, TimeScope::Host));
    }
}

/// The wall time alone, for what the node measures or shows but does not
/// order: deadlines, ages, presence.
impl TimeAuthority {
    #[must_use]
    pub fn now_ms(&self) -> u64 {
        self.wall.now_ms()
    }

    #[must_use]
    pub fn now_ms_i64(&self) -> i64 {
        self.wall.now_ms_i64()
    }

    #[must_use]
    pub fn now_secs(&self) -> u64 {
        self.wall.now_secs()
    }
}

/// The same wall time, for the engines, which know only a [`Clock`].
impl Clock for TimeAuthority {
    fn now_ms(&self) -> u64 {
        self.now_ms()
    }
}

/// The node's time for a part of the application that runs beside the Host in
/// its process and builds signals of its own, such as the desktop's video
/// relay changes. It asks here and keeps no clock.
impl super::Host {
    /// The time of something decided now in `community_id`.
    #[must_use = "a time given out is sent with what it orders"]
    pub fn stamp_in(&self, community_id: &str) -> HybridTime {
        (self.ctx.clock).stamp(&TimeScope::Community(community_id.to_owned()))
    }

    /// The time of a change made now to a document our own devices share, after
    /// the change `seen` it replaces. It is stored in that document, which is
    /// read again before the next one.
    #[must_use = "a time given out is stored with what it orders"]
    pub fn stamp_after(&self, seen: ReceivedTime) -> HybridTime {
        let _ = self.ctx.clock.observe(&TimeScope::Host, seen);
        self.ctx.clock.stamp(&TimeScope::Host)
    }

    /// Where something received from a verified member of `community_id`
    /// goes in the order.
    #[must_use = "what was received is ordered by this time"]
    pub fn place_in(&self, community_id: &str, received: ReceivedTime) -> HybridTime {
        let scope = TimeScope::Community(community_id.to_owned());
        self.ctx.clock.observe(&scope, received).time()
    }
}

/// The next time after `held`, or the wall clock when that is later.
fn after(held: HybridTime, now_ms: u64) -> HybridTime {
    if now_ms > held.wall_ms {
        HybridTime {
            wall_ms: now_ms,
            tick: 0,
        }
    } else {
        held.next()
    }
}

#[cfg(test)]
#[path = "time_tests.rs"]
mod tests;
