//! [`ReorderWindow`] — delivers items in sequence order, whatever order they
//! arrive in.
//!
//! An item that is next in sequence goes straight to the caller. An item
//! ahead of it waits, in a queue sorted by sequence, until what it waits on
//! arrives. So the window's memory is that of the items waiting: none
//! before the first arrives out of order, never more than `limit` allows,
//! and returned once a burst has passed ([`release_unused`]).
//!
//! The window has one owner. Producers on several threads hand their items
//! to it over a channel or a [`DispatchQueue`](crate::DispatchQueue).
//!
//! # Cost
//!
//! An item in sequence, and one after every item waiting, takes constant
//! time. An item between two that wait is placed by binary search and
//! shifts the shorter side of the queue.

use core::fmt;
use std::collections::VecDeque;

/// The entries a queue keeps room for once it has held any, so that small
/// gaps do not allocate again and again.
pub const KEPT: usize = 32;

/// Make sure a queue has room for one more item. A full one is given room
/// for twice as many, at least [`KEPT`], if `may_grow` allows a capacity
/// of that many entries. `false`, and the queue is as it was, when it does
/// not.
pub fn make_room<T>(queue: &mut VecDeque<T>, may_grow: impl FnOnce(usize) -> bool) -> bool {
    if queue.len() < queue.capacity() {
        return true;
    }
    let larger = (queue.capacity() * 2).max(KEPT);
    if !may_grow(larger) {
        return false;
    }
    queue.reserve_exact(larger - queue.len());
    true
}

/// Return the memory of a queue that is at most a quarter full, down to
/// room for twice what it holds and never below [`KEPT`] entries.
///
/// A queue doubles when it is full and shrinks at a quarter, so between two
/// allocations it takes or lets go of a number of items in proportion to
/// its size.
pub fn release_unused<T>(queue: &mut VecDeque<T>) {
    if queue.capacity() > KEPT && queue.len() <= queue.capacity() / 4 {
        queue.shrink_to((queue.len() * 2).next_power_of_two().max(KEPT));
    }
}

/// Why [`ReorderWindow::accept`] did not take an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// The sequence is below the next one: its item was delivered.
    Delivered,
    /// An item with this sequence is waiting.
    Held,
    /// The sequence is at or beyond `end`, the first outside the window.
    Beyond {
        /// The first sequence outside the window.
        end: u64,
    },
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Delivered => f.write_str("already delivered"),
            Self::Held => f.write_str("already held"),
            Self::Beyond { end } => write!(f, "beyond the window, which ends at {end}"),
        }
    }
}

impl std::error::Error for Refused {}

/// Delivers items in sequence order, holding those that arrive early.
pub struct ReorderWindow<T> {
    /// The sequence to deliver next. Everything below it is delivered.
    next: u64,
    /// How many sequences, from `next`, the window takes.
    limit: usize,
    /// What waits, in ascending sequence. Every sequence in it is above
    /// `next`: the item of `next` itself is delivered as it arrives.
    held: VecDeque<(u64, T)>,
}

impl<T> ReorderWindow<T> {
    /// A window of `limit` sequences, starting at sequence 0.
    ///
    /// # Panics
    ///
    /// When `limit` is zero: such a window takes nothing.
    pub fn new(limit: usize) -> Self {
        Self::starting_at(limit, 0)
    }

    /// A window of `limit` sequences, everything below `next` counting as
    /// delivered.
    ///
    /// # Panics
    ///
    /// When `limit` is zero: such a window takes nothing.
    pub fn starting_at(limit: usize, next: u64) -> Self {
        assert!(limit > 0, "a window of no sequences takes nothing");
        Self { next, limit, held: VecDeque::new() }
    }

    /// Take the item of `seq`. The items it makes deliverable, itself
    /// first, are each given to `deliver` in sequence order. Returns how
    /// many were: zero when the item waits.
    ///
    /// # Errors
    ///
    /// [`Refused`]; the item is dropped and the window is unchanged.
    pub fn accept(&mut self, seq: u64, item: T, mut deliver: impl FnMut(u64, T)) -> Result<usize, Refused> {
        let end = self.end();
        if seq < self.next {
            return Err(Refused::Delivered);
        }
        if seq >= end {
            return Err(Refused::Beyond { end });
        }
        if seq != self.next {
            return self.hold(seq, item).map(|()| 0);
        }
        // Below `end`, so below `u64::MAX`.
        self.next += 1;
        deliver(seq, item);
        let mut delivered = 1;
        while let Some((seq, item)) = self.take_next() {
            deliver(seq, item);
            delivered += 1;
        }
        release_unused(&mut self.held);
        Ok(delivered)
    }

    /// Keep the item of `seq`, which is above `next` and within the window.
    fn hold(&mut self, seq: u64, item: T) -> Result<(), Refused> {
        let at = match self.held.back() {
            Some((last, _)) if *last >= seq => match self.held.binary_search_by_key(&seq, |(held, _)| *held) {
                Ok(_) => return Err(Refused::Held),
                Err(at) => at,
            },
            _ => self.held.len(),
        };
        self.held.insert(at, (seq, item));
        Ok(())
    }

    /// The item of `next`, when it is waiting.
    fn take_next(&mut self) -> Option<(u64, T)> {
        if self.held.front()?.0 != self.next {
            return None;
        }
        self.next += 1;
        self.held.pop_front()
    }

    /// Make sure one more item can wait, growing only if `may_grow` allows
    /// the capacity ([`make_room`]). Without it the window grows as it
    /// needs to.
    pub fn make_room(&mut self, may_grow: impl FnOnce(usize) -> bool) -> bool {
        make_room(&mut self.held, may_grow)
    }

    /// Drop the item that waits furthest ahead, the last one needed, to
    /// make room for one before it. Its sequence is missing again.
    pub fn drop_furthest(&mut self) -> Option<(u64, T)> {
        self.held.pop_back()
    }

    /// The sequence to deliver next: every one below it is delivered.
    pub fn next(&self) -> u64 {
        self.next
    }

    /// The first sequence outside the window. `u64::MAX` is never inside.
    pub fn end(&self) -> u64 {
        self.next.saturating_add(self.limit as u64)
    }

    /// How many items wait.
    pub fn len(&self) -> usize {
        self.held.len()
    }

    /// Whether no item waits.
    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    /// The sequences of the items that wait, in ascending order.
    pub fn held(&self) -> impl DoubleEndedIterator<Item = u64> + '_ {
        self.held.iter().map(|(seq, _)| *seq)
    }

    /// The first run of missing sequences, first and last: from the next
    /// one to the last before the first item that waits. `None` when no
    /// item waits.
    pub fn gap(&self) -> Option<(u64, u64)> {
        self.held.front().map(|(first, _)| (self.next, first - 1))
    }

    /// The items the window has room for without allocating.
    pub fn capacity(&self) -> usize {
        self.held.capacity()
    }
}

impl<T> fmt::Debug for ReorderWindow<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReorderWindow")
            .field("next", &self.next)
            .field("end", &self.end())
            .field("held", &self.held.len())
            .finish_non_exhaustive()
    }
}

#[cfg(all(test, not(loom)))]
mod tests {
    use super::*;

    /// The sequences `accept` delivers for `seq`, whose item is `seq`
    /// itself.
    fn accept(window: &mut ReorderWindow<u64>, seq: u64) -> Result<Vec<u64>, Refused> {
        let mut delivered = Vec::new();
        let count = window.accept(seq, seq, |at, item| {
            assert_eq!(at, item, "an item is delivered under its own sequence");
            delivered.push(at);
        })?;
        assert_eq!(count, delivered.len());
        Ok(delivered)
    }

    #[test]
    fn items_in_sequence_are_delivered_as_they_arrive_and_allocate_nothing() {
        let mut window = ReorderWindow::new(8192);
        assert_eq!(window.capacity(), 0, "an idle window owns no memory");
        for seq in 0..10_000 {
            assert_eq!(accept(&mut window, seq), Ok(vec![seq]));
        }
        assert_eq!((window.next(), window.capacity()), (10_000, 0));
    }

    #[test]
    fn an_early_item_waits_for_what_precedes_it() {
        let mut window = ReorderWindow::new(8);
        for seq in [2, 1, 4] {
            assert_eq!(accept(&mut window, seq), Ok(vec![]));
        }
        assert_eq!(accept(&mut window, 0), Ok(vec![0, 1, 2]));
        assert_eq!((window.next(), window.len()), (3, 1));
        assert_eq!(accept(&mut window, 3), Ok(vec![3, 4]));
        assert!(window.is_empty());
    }

    #[test]
    fn each_refusal_names_its_cause_and_changes_nothing() {
        let mut window = ReorderWindow::new(4);
        assert_eq!(accept(&mut window, 0), Ok(vec![0]));
        assert_eq!(accept(&mut window, 2), Ok(vec![]));
        assert_eq!(accept(&mut window, 0), Err(Refused::Delivered));
        assert_eq!(accept(&mut window, 2), Err(Refused::Held));
        assert_eq!(accept(&mut window, 5), Err(Refused::Beyond { end: 5 }));
        assert_eq!((window.next(), window.held().collect::<Vec<_>>()), (1, vec![2]));
        assert_eq!(accept(&mut window, 1), Ok(vec![1, 2]));
    }

    #[test]
    fn an_item_held_twice_is_delivered_as_it_first_arrived() {
        let mut window = ReorderWindow::new(4);
        assert_eq!(window.accept(1, "first", |_, _| {}), Ok(0));
        assert_eq!(window.accept(1, "second", |_, _| {}), Err(Refused::Held));
        let mut delivered = Vec::new();
        window.accept(0, "zero", |_, item| delivered.push(item)).unwrap();
        assert_eq!(delivered, ["zero", "first"]);
    }

    #[test]
    fn the_gap_is_the_first_run_of_missing_sequences() {
        let mut window = ReorderWindow::new(16);
        assert_eq!(window.gap(), None);
        for seq in [0, 3, 7] {
            accept(&mut window, seq).unwrap();
        }
        assert_eq!(window.gap(), Some((1, 2)));
        assert_eq!(window.held().next_back(), Some(7));
        accept(&mut window, 1).unwrap();
        assert_eq!(window.gap(), Some((2, 2)));
        accept(&mut window, 2).unwrap();
        assert_eq!(window.gap(), Some((4, 6)));
    }

    #[test]
    fn the_furthest_item_dropped_is_missing_again() {
        let mut window = ReorderWindow::new(8);
        assert_eq!(window.drop_furthest(), None);
        for seq in [1, 4, 2] {
            accept(&mut window, seq).unwrap();
        }
        assert_eq!(window.drop_furthest(), Some((4, 4)));
        assert_eq!(accept(&mut window, 4), Ok(vec![]), "it is taken when it comes again");
        assert_eq!(accept(&mut window, 0), Ok(vec![0, 1, 2]));
        assert_eq!(window.gap(), Some((3, 3)));
    }

    #[test]
    fn a_window_of_one_takes_only_the_next_item() {
        let mut window = ReorderWindow::new(1);
        assert_eq!(accept(&mut window, 1), Err(Refused::Beyond { end: 1 }));
        assert_eq!(accept(&mut window, 0), Ok(vec![0]));
        assert_eq!(accept(&mut window, 1), Ok(vec![1]));
    }

    #[test]
    fn a_window_continues_from_where_it_is_started() {
        let mut window = ReorderWindow::starting_at(4, 100);
        assert_eq!(accept(&mut window, 99), Err(Refused::Delivered));
        assert_eq!(accept(&mut window, 101), Ok(vec![]));
        assert_eq!(accept(&mut window, 100), Ok(vec![100, 101]));
    }

    #[test]
    fn the_last_sequence_is_never_taken() {
        let mut window = ReorderWindow::starting_at(4, u64::MAX - 2);
        assert_eq!(accept(&mut window, u64::MAX), Err(Refused::Beyond { end: u64::MAX }));
        assert_eq!(accept(&mut window, u64::MAX - 1), Ok(vec![]));
        assert_eq!(accept(&mut window, u64::MAX - 2), Ok(vec![u64::MAX - 2, u64::MAX - 1]));
        assert_eq!(accept(&mut window, u64::MAX), Err(Refused::Beyond { end: u64::MAX }));
    }

    #[test]
    fn memory_follows_what_waits_and_is_returned_after_a_burst() {
        const LIMIT: usize = 8192;
        let mut window = ReorderWindow::new(LIMIT);
        accept(&mut window, LIMIT as u64 - 1).unwrap();
        assert!(window.capacity() <= KEPT, "one item far ahead costs one entry, not the distance to it");
        for seq in 1..LIMIT as u64 - 1 {
            accept(&mut window, seq).unwrap();
        }
        assert_eq!(window.len(), LIMIT - 1);
        assert!(window.capacity() <= LIMIT, "{} entries for a window of {LIMIT}", window.capacity());
        assert_eq!(accept(&mut window, 0).unwrap().len(), LIMIT);
        assert_eq!(window.capacity(), KEPT);
    }

    #[test]
    fn a_queue_more_than_a_quarter_full_keeps_its_memory() {
        let mut queue: VecDeque<u64> = (0..256).collect();
        let full = queue.capacity();
        queue.drain(..full.min(256) / 2);
        release_unused(&mut queue);
        assert_eq!(queue.capacity(), full);
        queue.truncate(8);
        release_unused(&mut queue);
        assert_eq!((queue.capacity(), queue.len()), (KEPT, 8));
    }

    #[test]
    fn a_full_queue_grows_only_to_the_capacity_it_is_allowed() {
        let mut queue: VecDeque<u64> = VecDeque::new();
        assert!(!make_room(&mut queue, |_| false));
        assert_eq!(queue.capacity(), 0, "a refusal allocates nothing");
        assert!(make_room(&mut queue, |entries| entries == KEPT));
        assert_eq!(queue.capacity(), KEPT);
        queue.extend(0..KEPT as u64 - 1);
        assert!(make_room(&mut queue, |_| panic!("there is room for one more")));
        queue.push_back(0);
        assert!(make_room(&mut queue, |entries| entries == 2 * KEPT));
        assert_eq!((queue.capacity(), queue.len()), (2 * KEPT, KEPT));
    }

    #[test]
    fn what_waits_is_dropped_with_the_window() {
        let item = std::rc::Rc::new(());
        let mut window = ReorderWindow::new(8);
        for seq in [1, 3] {
            window.accept(seq, item.clone(), |_, _| {}).unwrap();
        }
        assert_eq!(std::rc::Rc::strong_count(&item), 3);
        drop(window);
        assert_eq!(std::rc::Rc::strong_count(&item), 1);
    }

    #[test]
    #[should_panic(expected = "takes nothing")]
    fn a_window_of_none_is_refused() {
        let _ = ReorderWindow::<u64>::new(0);
    }
}
