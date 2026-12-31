//! Phase 16 — Per-community video reassembly state.
//!
//! Wraps `Reassembler` (per-community) + the local sender's announced
//! stream-id set + each stream's last accepted `TopologyChange`. Hosted on AppState (src-tauri); methods here are pure and
//! parking_lot-locked so multiple concurrent senders + receivers
//! don't collide.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use parking_lot::Mutex;
use rekindle_types::hybrid_time::HybridTime;

use crate::reassembler::{ReassembledFrame, Reassembler};
use crate::{VideoFragment, VideoParityFragment};

/// Per-community reassembly state plus a set of stream_ids the local
/// sender has already announced via `TopologyChange`. Lives on
/// `AppState` so multiple active video streams across communities
/// don't collide.
#[derive(Default)]
pub struct VideoReassemblyState {
    inner: Mutex<HashMap<String, Reassembler>>,
    /// `(community_id, stream_id)` pairs we've broadcast a
    /// `TopologyChange { reason: "initial" }` for. Cleared on logout
    /// via `clear()`. Bounded growth: one entry per concurrent
    /// outbound video stream — typically 1 or 2 per community.
    started_streams: Mutex<HashSet<(String, [u8; 16])>>,
    /// Architecture §10.6 + §22 — the time and sender of each stream's last
    /// accepted `TopologyChange`. When two peers switch the relay at once
    /// (mesh ↔ SFU), the later wins and the other is dropped, so the
    /// reassembler doesn't flap between relays. Keyed by
    /// `(community_id, stream_id)`.
    last_topology: Mutex<HashMap<(String, [u8; 16]), (HybridTime, String)>>,
    /// Clock (ms) of the last key request per `(community_id, sender)`
    /// (plan C7.20) — one request per window even at 15 fps of frames
    /// under a key we lack.
    last_key_request_ms: Mutex<HashMap<(String, String), u32>>,
}

/// Frames under a key we lack within this window of a request to their
/// sender don't fire another (its push is on the way or was lost; one
/// request per window recovers either).
pub const KEY_REQUEST_DEBOUNCE_MS: u32 = 10_000;

impl VideoReassemblyState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Return true if this is the first call for `(community_id,
    /// stream_id)` since startup — used by `send_video_frame` to emit
    /// exactly one `TopologyChange { reason: "initial" }` per stream.
    pub fn mark_stream_started(&self, community_id: &str, stream_id: [u8; 16]) -> bool {
        let mut set = self.started_streams.lock();
        set.insert((community_id.to_string(), stream_id))
    }

    /// Ingest a data fragment for `community_id` from `sender_hex` and
    /// return the reassembled frame when complete. Errors map to
    /// `tracing::warn!` at the caller — they're recoverable; we just
    /// drop malformed fragments.
    pub fn ingest(
        &self,
        community_id: &str,
        sender_hex: &str,
        fragment: VideoFragment,
        now_ms: u32,
    ) -> Option<ReassembledFrame> {
        let mut map = self.inner.lock();
        let reassembler = map.entry(community_id.to_string()).or_default();
        match reassembler.ingest(sender_hex, fragment, now_ms) {
            Ok(frame) => frame,
            Err(e) => {
                tracing::warn!(community = %community_id, error = %e, "video fragment dropped");
                None
            }
        }
    }

    /// Ingest an FEC parity fragment. Returns `Some(frame)` if the
    /// parity completes the frame's reconstruction (combined with
    /// already-received data fragments).
    pub fn ingest_parity(
        &self,
        community_id: &str,
        sender_hex: &str,
        fragment: VideoParityFragment,
        now_ms: u32,
    ) -> Option<ReassembledFrame> {
        let mut map = self.inner.lock();
        let reassembler = map.entry(community_id.to_string()).or_default();
        match reassembler.ingest_parity(sender_hex, fragment, now_ms) {
            Ok(frame) => frame,
            Err(e) => {
                tracing::warn!(community = %community_id, error = %e, "video parity fragment dropped");
                None
            }
        }
    }

    /// Drop pending fragments for a stream — invoked when the local
    /// receiver sends a `KeyframeRequest`.
    pub fn reset_stream(&self, community_id: &str, stream_id: [u8; 16], sender_hex: &str) {
        let mut map = self.inner.lock();
        if let Some(reassembler) = map.get_mut(community_id) {
            reassembler.reset_stream(stream_id, sender_hex);
        }
    }

    /// Forget a community's reassembly state on logout / leave.
    pub fn forget(&self, community_id: &str) {
        self.inner.lock().remove(community_id);
        self.started_streams
            .lock()
            .retain(|(cid, _)| cid != community_id);
        self.last_topology
            .lock()
            .retain(|(cid, _), _| cid != community_id);
        self.last_key_request_ms
            .lock()
            .retain(|(cid, _), _| cid != community_id);
    }

    pub fn clear(&self) {
        self.inner.lock().clear();
        self.started_streams.lock().clear();
        self.last_topology.lock().clear();
        self.last_key_request_ms.lock().clear();
    }

    /// Debounce gate for asking `sender` for a key: returns `true` (and
    /// stamps the clock) at most once per [`KEY_REQUEST_DEBOUNCE_MS`] per
    /// `(community, sender)`.
    pub fn should_request_key(&self, community_id: &str, sender: &str, now_ms: u32) -> bool {
        let mut map = self.last_key_request_ms.lock();
        let key = (community_id.to_string(), sender.to_string());
        match map.get(&key) {
            Some(last) if now_ms.wrapping_sub(*last) < KEY_REQUEST_DEBOUNCE_MS => false,
            _ => {
                map.insert(key, now_ms);
                true
            }
        }
    }

    /// Architecture §10.6 + §22 tie-break — whether the `TopologyChange` of
    /// `(community, stream)` that `sender` made at `time` is later than the
    /// last one accepted, and so replaces it. Equal times are settled by the
    /// sender, so every receiver keeps the same one whatever order the two
    /// arrive in.
    pub fn accept_topology_change(
        &self,
        community_id: &str,
        stream_id: [u8; 16],
        time: HybridTime,
        sender: &str,
    ) -> bool {
        let change = (time, sender.to_string());
        let mut last = self.last_topology.lock();
        match last.entry((community_id.to_string(), stream_id)) {
            Entry::Occupied(held) if change <= *held.get() => false,
            Entry::Occupied(mut held) => {
                held.insert(change);
                true
            }
            Entry::Vacant(first) => {
                first.insert(change);
                true
            }
        }
    }
}
