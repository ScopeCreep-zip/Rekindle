//! The sender's retention of its own outbound packets, for AUDIT_REPLAY.
//!
//! A peer's AUDIT_GAP names sequences of ours it has not chained; the
//! answer is the packets we sent under them. Every packet this end writes
//! is retained by the write task, the one seam all outbound wire passes
//! through (`io::uring_write_task`, `io::write_task`), under the
//! session_seq its envelope carries. The packet's buffer is moved in, not
//! copied: a small frame's `Vec<u8>`, a bulk frame's pooled `WireBuf`.
//!
//! The peer reports in every PING and PONG (`remote_next_seq`) the
//! sequence below which it has chained everything; no gap it names can lie
//! below it, so the packets below it are released
//! ([`RetentionBuffer::release_below`]). Beyond `max_frames` or `max_bytes`
//! the oldest packets are evicted; a gap naming one is unfillable
//! (`audit::replay::Unfillable`).

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::Ordering;

use crate::v4::bulk::counters;
use crate::v4::io::lane_channels::BulkFrame;
use crate::v4::wire::constants::ENVELOPE_LEN;
use crate::v4::wire::envelope::offsets;

#[derive(Debug, Clone)]
pub struct RetentionConfig {
    pub max_frames: usize,
    pub max_bytes: usize,
    /// The most bulk packets retained in their send buffers. Each keeps a
    /// buffer of the send pool until it is released or evicted, so a
    /// connection lowers this to half its send pool
    /// (`io::connection::prepare_connection`).
    pub max_pooled: usize,
}

impl Default for RetentionConfig {
    fn default() -> Self {
        Self { max_frames: 65536, max_bytes: 256 * 1024 * 1024, max_pooled: 4 }
    }
}

/// The session_seq a whole wire packet's envelope carries; `None` for
/// bytes shorter than an envelope.
#[must_use]
pub fn session_seq_of(packet: &[u8]) -> Option<u64> {
    let seq = packet.get(offsets::SESSION_SEQ..offsets::SESSION_SEQ + 8)?;
    (packet.len() >= ENVELOPE_LEN).then(|| u64::from_le_bytes(seq.try_into().expect("8 bytes")))
}

/// Outbound packets by session_seq, bounded by count and bytes.
pub struct RetentionBuffer {
    config: RetentionConfig,
    packets: BTreeMap<u64, BulkFrame>,
    total_bytes: usize,
    /// The sequences of the retained packets that hold a pooled buffer,
    /// oldest retained first.
    pooled: VecDeque<u64>,
}

impl RetentionBuffer {
    #[must_use]
    pub fn new(config: RetentionConfig) -> Self {
        Self { config, packets: BTreeMap::new(), total_bytes: 0, pooled: VecDeque::new() }
    }

    /// Stop holding the packet under `session_seq`, if one is held.
    fn take(&mut self, session_seq: u64) -> Option<BulkFrame> {
        let packet = self.packets.remove(&session_seq)?;
        self.total_bytes = self.total_bytes.saturating_sub(packet.len());
        if matches!(packet, BulkFrame::Pooled(_)) {
            self.pooled.retain(|seq| *seq != session_seq);
        }
        Some(packet)
    }

    /// Retain a whole outbound wire packet under the session_seq its
    /// envelope carries, evicting the oldest beyond the bounds.
    ///
    /// # Panics
    ///
    /// When `packet` is shorter than an envelope: every packet the encoder
    /// produces carries one.
    pub fn retain(&mut self, packet: BulkFrame) {
        let seq = session_seq_of(&packet).expect("an outbound packet carries its envelope");
        let len = packet.len();
        drop(self.take(seq));
        if matches!(packet, BulkFrame::Pooled(_)) {
            self.pooled.push_back(seq);
        }
        self.packets.insert(seq, packet);
        self.total_bytes += len;
        counters::DIAG_RETENTION_STORED_BYTES.fetch_add(len as u64, Ordering::Relaxed);
        counters::DIAG_RETENTION_STORED_FRAMES.fetch_add(1, Ordering::Relaxed);
        self.evict();
    }

    /// The retained packet sent under `session_seq`.
    #[must_use]
    pub fn get(&self, session_seq: u64) -> Option<&[u8]> {
        self.packets.get(&session_seq).map(|packet| &**packet)
    }

    /// Release the packet sent under `session_seq`; whether one was held.
    pub fn remove(&mut self, session_seq: u64) -> bool {
        self.take(session_seq).is_some()
    }

    /// Release every packet below `next_seq`: the peer has chained them.
    /// Returns how many were released.
    pub fn release_below(&mut self, next_seq: u64) -> usize {
        let kept = self.packets.split_off(&next_seq);
        let released = std::mem::replace(&mut self.packets, kept);
        let bytes: usize = released.values().map(|packet| packet.len()).sum();
        self.total_bytes = self.total_bytes.saturating_sub(bytes);
        self.pooled.retain(|seq| *seq >= next_seq);
        released.len()
    }

    /// How many retained packets hold a pooled buffer.
    #[must_use]
    pub fn pooled_count(&self) -> usize {
        self.pooled.len()
    }

    #[must_use]
    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    #[must_use]
    pub fn frame_count(&self) -> usize {
        self.packets.len()
    }

    fn evict(&mut self) {
        // Pooled buffers first: the send pool needs them back.
        while self.pooled.len() > self.config.max_pooled {
            let Some(oldest) = self.pooled.front().copied() else { break };
            drop(self.take(oldest));
        }
        while self.packets.len() > self.config.max_frames || self.total_bytes > self.config.max_bytes {
            let Some(oldest) = self.packets.keys().next().copied() else { break };
            drop(self.take(oldest));
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A packet of `len` bytes whose envelope names `seq` and the length of
    /// the body after it.
    pub(crate) fn packet(seq: u64, len: usize) -> Vec<u8> {
        let mut packet = vec![0xAB; len.max(ENVELOPE_LEN)];
        let body_len = u32::try_from(packet.len() - ENVELOPE_LEN).expect("a test packet's body fits a u32");
        packet[offsets::BODY_LEN..offsets::BODY_LEN + 4].copy_from_slice(&body_len.to_le_bytes());
        packet[offsets::SESSION_SEQ..offsets::SESSION_SEQ + 8].copy_from_slice(&seq.to_le_bytes());
        packet
    }

    fn buffer(max_frames: usize, max_bytes: usize) -> RetentionBuffer {
        RetentionBuffer::new(RetentionConfig { max_frames, max_bytes, max_pooled: 2 })
    }

    /// A pool of `count` 64-byte buffers, all made.
    fn pool(count: usize) -> crate::v4::bulk::pool::WireBufPool {
        crate::v4::bulk::pool::test_pool(count, crate::v4::bulk::Policy::default())
    }

    fn pooled(pool: &crate::v4::bulk::pool::WireBufPool, seq: u64) -> BulkFrame {
        let mut wire = pool.try_acquire(64, crate::v4::bulk::Class::Bulk).expect("a buffer is free");
        wire.inner_mut().extend_from_slice(&packet(seq, 64));
        BulkFrame::Pooled(wire)
    }

    #[test]
    fn retention_gives_pooled_buffers_back_beyond_its_bound() {
        let pool = pool(4);
        let mut retention = buffer(64, 1 << 20);
        retention.retain(BulkFrame::Plain(packet(0, 40)));
        for seq in 1..=3 {
            retention.retain(pooled(&pool, seq));
        }
        // The oldest pooled packet went; the small frame older than it
        // holds no buffer and stays.
        assert_eq!(retention.pooled_count(), 2);
        assert!(retention.get(0).is_some() && retention.get(1).is_none() && retention.get(3).is_some());
        assert_eq!(pool.stats().free, 2, "the evicted packet's buffer is back in its pool");

        assert_eq!(retention.release_below(3), 2);
        assert_eq!((retention.pooled_count(), pool.stats().free), (1, 3));
        assert!(retention.remove(3));
        assert_eq!((retention.pooled_count(), pool.stats().free), (0, 4));
    }

    #[test]
    fn a_packet_is_retained_under_its_envelopes_sequence() {
        let mut retention = buffer(8, 1 << 20);
        retention.retain(BulkFrame::Plain(packet(7, 40)));
        assert_eq!(retention.get(7), Some(packet(7, 40).as_slice()));
        assert_eq!(retention.get(6), None);
        assert_eq!(retention.total_bytes(), 40);
    }

    #[test]
    fn a_pooled_packet_is_retained_without_a_copy() {
        let pool = pool(1);
        let wire = pooled(&pool, 3);
        let address = wire.as_ptr();
        let mut retention = buffer(8, 1 << 20);
        retention.retain(wire);
        assert_eq!(retention.get(3).map(<[u8]>::as_ptr), Some(address));
    }

    #[test]
    fn packets_below_the_peers_progress_are_released() {
        let mut retention = buffer(8, 1 << 20);
        for seq in 0..5 {
            retention.retain(BulkFrame::Plain(packet(seq, 32)));
        }
        assert_eq!(retention.release_below(3), 3);
        assert_eq!(retention.frame_count(), 2);
        assert_eq!(retention.total_bytes(), 64);
        assert!(retention.get(2).is_none() && retention.get(3).is_some());
        assert_eq!(retention.release_below(3), 0);
    }

    #[test]
    fn the_oldest_packets_are_evicted_beyond_either_bound() {
        let mut by_count = buffer(2, 1 << 20);
        for seq in 0..3 {
            by_count.retain(BulkFrame::Plain(packet(seq, 32)));
        }
        assert!(by_count.get(0).is_none() && by_count.get(2).is_some());

        let mut by_bytes = buffer(8, 100);
        for seq in 0..4 {
            by_bytes.retain(BulkFrame::Plain(packet(seq, 40)));
        }
        assert_eq!(by_bytes.frame_count(), 2);
        assert_eq!(by_bytes.total_bytes(), 80);
        assert!(by_bytes.get(1).is_none() && by_bytes.get(3).is_some());
    }

    #[test]
    fn bytes_shorter_than_an_envelope_have_no_sequence() {
        assert_eq!(session_seq_of(&[0; 16]), None);
        assert_eq!(session_seq_of(&packet(9, 32)), Some(9));
    }
}
