//! Claiming a data root: its lock, its layout check and its time.

use std::sync::Arc;

use rekindle_db::{lock::NodeLock, paths::DataRoot};
use rekindle_ipc::NodeClock;

use super::time::TimeAuthority;

/// A data root this process holds: its `NodeLock` is taken and its layout
/// checked. Only [`claim`] makes one, so the lock is taken once per process
/// (a second `flock` on a new descriptor fails, `rekindle_db::lock`).
///
/// The root's time comes with it. A root has one time authority, as it has one
/// node: what holds the lock holds the clock.
pub struct ClaimedRoot {
    root: DataRoot,
    time: Arc<TimeAuthority>,
    run: Arc<NodeClock>,
    _lock: NodeLock,
}

impl ClaimedRoot {
    /// The claimed data root.
    #[must_use]
    pub fn root(&self) -> &DataRoot {
        &self.root
    }

    /// The root's one time authority.
    pub(super) fn time(&self) -> Arc<TimeAuthority> {
        Arc::clone(&self.time)
    }

    /// The node's time in this run, which every frame to a frontend is
    /// stamped with. It is there before the host starts, since the desktop's
    /// first window is.
    #[must_use]
    pub fn run_clock(&self) -> Arc<NodeClock> {
        Arc::clone(&self.run)
    }
}

/// Take `root`'s node lock and run the layout check under it, before any
/// store opens (plan D1): a root laid out for another version is reset.
/// First, SQLite's initialization runs to completion
/// ([`rekindle_db::init_sqlite`], finding DB1b), so neither the Veilid
/// node's store nor a keyed open can be the process's first and race the
/// other; every host claims its root before it starts a node.
///
/// The root's time authority is made here, under the lock, and begins this
/// run's epoch. `wall` is the wall clock behind it, which it is the only reader
/// of: `SystemClock`, or the network simulator's.
///
/// # Errors
/// Another process holds the root, the layout check failed, or the run's epoch
/// could not be stored.
pub fn claim(root: DataRoot, wall: Arc<dyn rekindle_utils::Clock>) -> anyhow::Result<ClaimedRoot> {
    rekindle_db::init_sqlite();
    root.create_dirs()?;
    let lock = NodeLock::acquire(&root.data)?;
    rekindle_db::reset::apply(&root)?;
    tracing::info!(
        data = %root.data.display(),
        state = %root.state.display(),
        "data root claimed"
    );
    let time = Arc::new(TimeAuthority::of_root(wall, root.host_epoch())?);
    let begun = time.begin_host_epoch()?;
    let run = Arc::new(NodeClock::new(begun.epoch, Arc::clone(&time) as _));
    Ok(ClaimedRoot {
        root,
        time,
        run,
        _lock: lock,
    })
}
