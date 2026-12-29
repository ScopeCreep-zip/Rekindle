//! Gossip mesh peer tracking helpers and fan-out selection rules.

/// Compute the mesh fan-out degree for the current online population.
///
/// Architecture §3 line 315: `D = min(N, 6)` for `N ≤ 20`, `6` for
/// `21..=60`, `8` for `61+`. The dedup cache + 5-hop TTL guarantee
/// delivery without flooding even when most peers don't receive a
/// direct copy.
pub fn fanout_degree(online_count: usize) -> usize {
    match online_count {
        0 => 0,
        1..=20 => online_count.min(6),
        21..=60 => 6,
        _ => 8,
    }
}

#[cfg(test)]
#[path = "mesh_tests.rs"]
mod tests;
