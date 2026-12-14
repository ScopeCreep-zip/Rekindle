//! Fresh-start limits on each Host observing a group ring.

/// Rolling window for both group and directional start limits.
pub const GROUP_RING_QUOTA_WINDOW_MS: i64 = 60_000;
/// Starts allowed during one window, per group and per directional pair.
pub const MAX_STARTS: u32 = 2;

/// Whether the next start fits both limits. Counts exclude retries of the
/// same start and use only the current window.
#[must_use]
pub fn admits(group_starts: u32, pair_starts: u32) -> bool {
    group_starts < MAX_STARTS && pair_starts < MAX_STARTS
}
