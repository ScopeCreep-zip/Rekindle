//! Phase 21 REDO — SQLite-backed helpers for the community
//! presence adapter.
//!
//! Lifted out of `community_deps.rs` so the trait impl file stays
//! focused on the per-method dispatch. Two operations:
//!
//! - `compute_history_ranges` — the span of what we hold in each channel,
//!   to advertise the Shared Locker history.
//! - `upsert_discovered_member_rows` — atomic batch upsert of
//!   discovered registry members + delete of banned members.

use std::sync::Arc;

use rekindle_presence::DiscoveredMemberRow;

use crate::state::AppState;
use crate::state_helpers;
use rekindle_db::Db;

pub(super) async fn compute_history_ranges(
    state: &Arc<AppState>,
    pool: &Db,
    community_id: &str,
) -> Vec<rekindle_types::presence::HistoryRange> {
    let Ok(owner_key) = state_helpers::current_owner_key(state) else {
        return Vec::new();
    };
    let cid = community_id.to_string();
    pool.call(move |conn| {
        rekindle_db::repo::messages::channel::history_ranges(conn, &owner_key, &cid)
    })
    .await
    .unwrap_or_else(|error| {
        tracing::trace!(%error, "failed to compute history ranges — will advertise empty");
        Vec::new()
    })
}

pub(super) fn upsert_discovered_member_rows(
    state: &Arc<AppState>,
    pool: &Db,
    community_id: &str,
    rows: Vec<DiscoveredMemberRow>,
    banned_pseudonyms: Vec<String>,
    joined_at: i64,
) {
    let Ok(owner_key) = state_helpers::current_owner_key(state) else {
        return;
    };
    let cid = community_id.to_string();
    crate::db_helpers::db_fire(pool, "persist discovered registry members", move |conn| {
        use rekindle_db::repo::members;
        for banned in &banned_pseudonyms {
            members::delete(conn, &owner_key, &cid, banned)?;
        }
        for row in &rows {
            members::upsert_discovered(conn, &owner_key, &cid, row, joined_at)?;
        }
        Ok(())
    });
}
