//! Audit chain reorder buffer — advances the chain in strict session_seq
//! order regardless of rayon worker completion order.
//!
//! One instance per direction (outbound, inbound), over a `ReorderWindow`
//! of as many sequences as one gap can name. A link that arrives in order
//! is passed on without being held, so a chain without reordering owns no
//! buffer.
//!
//! Stall detection times the wait itself: the buffer is stalled when the
//! sequence at its head has been waited on, with links held behind it, for
//! longer than a configurable threshold. The clock starts when the wait
//! does, not when the chain last advanced: a chain that was quiet for
//! longer than the threshold is not stalled by the first two links that
//! then arrive out of order.
//!
//! The buffer reads no clock: every operation that depends on time takes
//! the instant it happens at (`clock::Instant`), so what it decides is a
//! function of its inputs alone.

use std::sync::Arc;
use std::time::Duration;

use rekindle_transport_buff::ReorderWindow;

use crate::v4::audit::chain::LinkInput;
use crate::v4::clock::Instant;
use crate::v4::audit::gap::{Gap, MAX_GAP_SEQS};
use crate::v4::audit::memory::{AuditMemory, Share};

/// Sliding-window reorder buffer for audit chain LinkInputs.
pub(crate) struct AuditReorderBuffer {
    window: ReorderWindow<LinkInput>,
    /// What the links held take of the process's limit; `None` for a
    /// buffer that is not limited.
    share: Option<Share>,
    /// Since when the sequence at the head has been waited on with links
    /// held behind it; `None` while nothing is held.
    waiting_since: Option<Instant>,
    /// Maximum duration without advancement before declaring a stall.
    max_stall_duration: Duration,
    /// When the head gap was last asked for; cleared when the buffer
    /// advances.
    last_request: Option<Instant>,
    /// Label for tracing.
    label: &'static str,
}

impl AuditReorderBuffer {
    pub fn with_label(label: &'static str, max_stall_duration: Duration) -> Self {
        Self {
            // The window bounds every gap: at least the largest
            // out-of-order distance expected.
            window: ReorderWindow::new(MAX_GAP_SEQS),
            share: None,
            waiting_since: None,
            max_stall_duration,
            last_request: None,
            label,
        }
    }

    /// This buffer, holding links only while `memory` has room for them.
    /// Without room the link furthest ahead is not kept, the one arriving
    /// or one held: it is the last to be needed. Its sequence is missing,
    /// and is asked for as any missing one is once the buffer waits on it.
    #[must_use]
    pub fn within(mut self, memory: &Arc<AuditMemory>) -> Self {
        self.share = Some(Share::of::<(u64, LinkInput)>(memory));
        self
    }

    /// The buffer advanced at `now`: the wait for the sequence that was at
    /// its head, and any request for its gap, are over. Links still held
    /// wait on a new head from `now`.
    fn advanced(&mut self, now: Instant) {
        self.waiting_since = (!self.window.is_empty()).then_some(now);
        self.last_request = None;
    }

    /// Insert a link arriving at `now` and pass every link now in order
    /// to `f`.
    pub fn insert_and_drain(&mut self, now: Instant, link: LinkInput, mut f: impl FnMut(LinkInput)) {
        let seq = link.session_seq;
        // Only a link the window would hold needs room.
        if seq > self.window.next() && seq < self.window.end() {
            let held = self.window.len();
            let Self { window, share, .. } = self;
            if share.as_mut().is_some_and(|share| !window.make_room(|entries| share.grow_to(entries))) {
                let furthest = self.window.held().next_back();
                tracing::debug!(seq, held, ?furthest, label = self.label, "audit_reorder: no room for another link");
                // One held already needs no room: it takes no other's place.
                if furthest.is_none_or(|furthest| furthest <= seq) || self.window.held().any(|held| held == seq) {
                    return;
                }
                self.window.drop_furthest();
            }
        }
        match self.window.accept(seq, link, |_, link| f(link)) {
            Ok(0) => {
                // The wait for the head starts with the first link held.
                self.waiting_since.get_or_insert(now);
                tracing::trace!(seq, held = self.window.len(), label = self.label, "audit_reorder: link held");
            }
            Ok(delivered) => {
                self.advanced(now);
                tracing::trace!(
                    seq,
                    delivered,
                    next = self.window.next(),
                    held = self.window.len(),
                    label = self.label,
                    "audit_reorder: chain advanced"
                );
            }
            Err(refused) => tracing::debug!(seq, %refused, label = self.label, "audit_reorder: link not taken"),
        }
        if let Some(share) = &mut self.share {
            share.shrink_to(self.window.capacity());
        }
    }

    /// The next session_seq this buffer expects to flush.
    pub fn next_expected(&self) -> u64 {
        self.window.next()
    }

    /// Whether the buffer is stalled at `now`: the sequence at its head
    /// has been waited on, with links held behind it, for longer than
    /// max_stall_duration.
    pub fn is_stalled(&self, now: Instant) -> bool {
        self.waited(now) > self.max_stall_duration
    }

    /// The sequence waited on is known at `now` to be on its way here (in
    /// a pipeline, not yet through it): it is not missing, so the wait for
    /// it starts over.
    pub fn hold(&mut self, now: Instant) {
        if self.waiting_since.is_some() {
            self.waiting_since = Some(now);
        }
    }

    /// How many links are held behind the sequence waited on.
    pub fn held(&self) -> usize {
        self.window.len()
    }

    /// Whether the head gap is to be asked for at `now`: the buffer is
    /// stalled and the gap was not asked for within the last stall
    /// interval. A `true` records the request, so a stall asks once per
    /// interval, not once per arriving frame.
    pub fn request_due(&mut self, now: Instant) -> bool {
        let asked_recently =
            self.last_request.is_some_and(|at| now.saturating_duration_since(at) <= self.max_stall_duration);
        if !self.is_stalled(now) || asked_recently {
            return false;
        }
        self.last_request = Some(now);
        true
    }

    /// Whether `seq` is in the head gap: a sequence this buffer waits on,
    /// and so one a replay may fill.
    pub fn is_missing(&self, seq: u64) -> bool {
        self.window.gap().is_some_and(|(start, end)| (start..=end).contains(&seq))
    }

    /// The run of missing seqs at the head of the buffer, from the one it
    /// waits on to the last before the first it holds; `None` when nothing
    /// is held. It lies within the window, so it is a `Gap`.
    pub fn gap(&self) -> Option<Gap> {
        let (start, end) = self.window.gap()?;
        Some(Gap::new(start, end).expect("a gap lies within the window, MAX_GAP_SEQS"))
    }

    /// How long, at `now`, the sequence at the head has been waited on;
    /// zero while nothing is held.
    pub fn waited(&self, now: Instant) -> Duration {
        self.waiting_since.map_or(Duration::ZERO, |since| now.saturating_duration_since(since))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STALL: Duration = Duration::from_millis(500);
    const TICK: Duration = Duration::from_nanos(1);

    fn link(session_seq: u64) -> LinkInput {
        LinkInput { session_seq, key_epoch: 0, envelope_hash: [0; 32], header_hash: [0; 32], ciphertext_hash: [0; 32] }
    }

    /// A buffer that chained 0 and came to hold 3 and 4 at `at`: it waits
    /// on 1 and 2 from then.
    fn waiting_on_one_and_two(at: Instant) -> AuditReorderBuffer {
        let mut buffer = AuditReorderBuffer::with_label("test", STALL);
        for seq in [0, 3, 4] {
            buffer.insert_and_drain(at, link(seq), |_| {});
        }
        buffer
    }

    #[test]
    fn a_chain_in_order_owns_no_buffer() {
        let start = Instant::from_nanos(1_000);
        let mut buffer = AuditReorderBuffer::with_label("test", STALL);
        for seq in 0..1_000 {
            buffer.insert_and_drain(start, link(seq), |_| {});
        }
        assert_eq!((buffer.next_expected(), buffer.window.capacity()), (1_000, 0));
    }

    #[test]
    fn a_link_with_no_room_is_missing_and_asked_for_in_its_turn() {
        use crate::v4::audit::memory::OWN;

        let start = Instant::from_nanos(1_000);
        let own = u64::try_from(OWN).unwrap();
        // Less than one link's room beside what the buffer owns.
        let memory = AuditMemory::new(std::num::NonZeroU64::MIN);
        let mut buffer = AuditReorderBuffer::with_label("test", STALL).within(&memory);
        // 0 is missing: 1 up to `own` are held, the two after find no room.
        for seq in 1..=own + 2 {
            buffer.insert_and_drain(start, link(seq), |_| panic!("0 is missing"));
        }
        assert_eq!((buffer.held(), memory.held()), (OWN, 0));
        assert_eq!(buffer.gap(), Some(Gap::new(0, 0).unwrap()));

        // A replay fills the first gap; a later packet shows the second.
        let mut chained = 0;
        buffer.insert_and_drain(start, link(0), |_| chained += 1);
        assert_eq!((chained, buffer.next_expected()), (own + 1, own + 1));
        buffer.insert_and_drain(start, link(own + 3), |_| panic!("two before it are missing"));
        assert_eq!(buffer.gap(), Some(Gap::new(own + 1, own + 2).unwrap()));
    }

    #[test]
    fn without_room_a_nearer_link_takes_the_place_of_the_furthest() {
        use crate::v4::audit::memory::OWN;

        let start = Instant::from_nanos(1_000);
        let own = u64::try_from(OWN).unwrap();
        let memory = AuditMemory::new(std::num::NonZeroU64::MIN);
        let mut buffer = AuditReorderBuffer::with_label("test", STALL).within(&memory);
        // 0 and 1 are missing, and there is room for no other.
        for seq in 2..own + 2 {
            buffer.insert_and_drain(start, link(seq), |_| panic!("0 is missing"));
        }
        buffer.insert_and_drain(start, link(1), |_| panic!("0 is missing"));
        assert_eq!(buffer.held(), OWN);
        let mut chained = 0;
        buffer.insert_and_drain(start, link(0), |_| chained += 1);
        assert_eq!((chained, buffer.next_expected()), (own + 1, own + 1), "1 was held, the furthest was not");
    }

    #[test]
    fn without_room_a_repeated_link_costs_no_other() {
        use crate::v4::audit::memory::OWN;

        let start = Instant::from_nanos(1_000);
        let own = u64::try_from(OWN).unwrap();
        let memory = AuditMemory::new(std::num::NonZeroU64::MIN);
        let mut buffer = AuditReorderBuffer::with_label("test", STALL).within(&memory);
        // 0 is missing, and there is room for no other; 1 comes again.
        for seq in (1..=own).chain([1]) {
            buffer.insert_and_drain(start, link(seq), |_| panic!("0 is missing"));
        }
        assert_eq!(buffer.held(), OWN);
        buffer.insert_and_drain(start, link(0), |_| {});
        assert_eq!(buffer.next_expected(), own + 1);
    }

    #[test]
    fn a_link_not_taken_neither_starts_nor_ends_a_wait() {
        let start = Instant::from_nanos(1_000);
        let mut buffer = AuditReorderBuffer::with_label("test", STALL);
        buffer.insert_and_drain(start, link(0), |_| {});
        // Chained already, with nothing held.
        buffer.insert_and_drain(start, link(0), |_| panic!("a link is chained once"));
        assert!(!buffer.is_stalled(start + STALL * 2));

        let mut buffer = waiting_on_one_and_two(start);
        // Held already.
        buffer.insert_and_drain(start + STALL, link(3), |_| panic!("nothing is in order"));
        assert_eq!((buffer.held(), buffer.waited(start + STALL)), (2, STALL));
    }

    #[test]
    fn a_quiet_chain_is_not_stalled_by_the_first_links_out_of_order() {
        let start = Instant::from_nanos(1_000);
        let mut buffer = AuditReorderBuffer::with_label("test", STALL);
        buffer.insert_and_drain(start, link(0), |_| {});
        // Quiet for ten stall intervals, nothing held.
        let later = start + STALL * 10;
        assert!(!buffer.is_stalled(later));
        buffer.insert_and_drain(later, link(2), |_| {});
        assert_eq!((buffer.held(), buffer.waited(later)), (1, Duration::ZERO), "the wait for 1 begins here");
        // Exactly the interval is not a stall; anything beyond it is.
        assert!(!buffer.is_stalled(later + STALL));
        assert!(buffer.is_stalled(later + STALL + TICK));
    }

    #[test]
    fn a_head_known_to_be_on_its_way_starts_the_wait_over() {
        let start = Instant::from_nanos(1_000);
        let mut buffer = waiting_on_one_and_two(start);
        let held_at = start + STALL * 2;
        assert!(buffer.is_stalled(held_at));
        buffer.hold(held_at);
        assert_eq!(buffer.waited(held_at + STALL), STALL);
        assert!(!buffer.is_stalled(held_at + STALL));
        assert!(buffer.is_stalled(held_at + STALL + TICK));
    }

    #[test]
    fn advancing_to_a_new_head_starts_the_wait_for_it() {
        let start = Instant::from_nanos(1_000);
        let mut buffer = waiting_on_one_and_two(start);
        // 1 arrives long after: 2 is the head from then, not from `start`.
        let advanced_at = start + STALL * 5;
        buffer.insert_and_drain(advanced_at, link(1), |_| {});
        assert_eq!((buffer.next_expected(), buffer.held()), (2, 2));
        assert_eq!(buffer.waited(advanced_at), Duration::ZERO);
        assert!(!buffer.is_stalled(advanced_at + STALL));
    }

    #[test]
    fn nothing_held_is_never_a_stall() {
        let start = Instant::from_nanos(1_000);
        let mut buffer = AuditReorderBuffer::with_label("test", STALL);
        buffer.insert_and_drain(start, link(0), |_| {});
        buffer.hold(start + STALL);
        let much_later = start + STALL * 100;
        assert_eq!(buffer.waited(much_later), Duration::ZERO);
        assert!(!buffer.is_stalled(much_later));
        assert!(!buffer.request_due(much_later));
    }

    #[test]
    fn only_the_sequences_waited_on_are_missing() {
        let buffer = waiting_on_one_and_two(Instant::from_nanos(1_000));
        let missing: Vec<u64> = (0..7).filter(|seq| buffer.is_missing(*seq)).collect();
        assert_eq!(missing, [1, 2]);
    }

    #[test]
    fn a_stall_asks_for_its_gap_once_until_the_interval_passes_again() {
        let start = Instant::from_nanos(1_000);
        let mut buffer = waiting_on_one_and_two(start);
        assert!(!buffer.request_due(start + STALL), "not yet stalled");
        let stalled = start + STALL + TICK;
        assert!(buffer.request_due(stalled));
        assert!(!buffer.request_due(stalled + STALL), "asked within the interval");
        assert!(buffer.request_due(stalled + STALL + TICK), "still unanswered an interval later");
    }

    #[test]
    fn filling_the_gap_ends_the_stall_and_releases_what_followed() {
        let start = Instant::from_nanos(1_000);
        let mut buffer = waiting_on_one_and_two(start);
        let stalled = start + STALL * 2;
        assert!(buffer.request_due(stalled));

        let mut chained = Vec::new();
        for seq in [1, 2] {
            buffer.insert_and_drain(stalled, link(seq), |entry| chained.push(entry.session_seq));
        }
        assert_eq!(chained, [1, 2, 3, 4]);
        assert_eq!(buffer.next_expected(), 5);
        assert!(!buffer.request_due(stalled + STALL * 10));
        assert!(!buffer.is_missing(5), "nothing is held, so nothing is waited on");
    }
}
