#![cfg(not(loom))]
//! [`ReorderWindow`] against a plain model of it, over arbitrary arrivals.
//!
//! The model keeps what waits in a `BTreeMap` and states the rules with no
//! regard to cost. After every arrival both have delivered the same items,
//! refused for the same cause, and hold the same sequences.

use std::collections::BTreeMap;

use proptest::prelude::*;
use rekindle_transport_buff::{Refused, ReorderWindow};

struct Model {
    next: u64,
    limit: u64,
    held: BTreeMap<u64, u32>,
}

impl Model {
    fn accept(&mut self, seq: u64, item: u32) -> Result<Vec<(u64, u32)>, Refused> {
        let end = self.next + self.limit;
        if seq < self.next {
            return Err(Refused::Delivered);
        }
        if seq >= end {
            return Err(Refused::Beyond { end });
        }
        if self.held.contains_key(&seq) {
            return Err(Refused::Held);
        }
        self.held.insert(seq, item);
        let mut delivered = Vec::new();
        while let Some(item) = self.held.remove(&self.next) {
            delivered.push((self.next, item));
            self.next += 1;
        }
        Ok(delivered)
    }
}

proptest! {
    #[test]
    fn a_window_does_what_its_model_does(
        limit in 1usize..=64,
        start in 0u64..1_000,
        // Each arrival is placed relative to the next sequence: behind it,
        // within the window, or beyond.
        arrivals in prop::collection::vec((-4i64..80, any::<u32>()), 0..512),
    ) {
        let mut window = ReorderWindow::starting_at(limit, start);
        let mut model = Model { next: start, limit: limit as u64, held: BTreeMap::new() };
        for (offset, item) in arrivals {
            let seq = model.next.saturating_add_signed(offset);
            let mut delivered = Vec::new();
            let accepted = window.accept(seq, item, |at, item| delivered.push((at, item)));
            let expected = model.accept(seq, item);
            prop_assert_eq!(accepted, expected.as_ref().map(Vec::len).map_err(|refused| *refused));
            prop_assert_eq!(delivered, expected.unwrap_or_default());
            prop_assert_eq!(window.next(), model.next);
            prop_assert_eq!(window.held().collect::<Vec<_>>(), model.held.keys().copied().collect::<Vec<_>>());
            prop_assert_eq!(window.gap(), model.held.keys().next().map(|first| (model.next, first - 1)));
        }
    }

    #[test]
    fn every_arrival_order_of_a_full_window_delivers_all_of_it_in_sequence(
        order in Just((0u64..64).collect::<Vec<_>>()).prop_shuffle(),
    ) {
        let mut window = ReorderWindow::new(64);
        let mut delivered = Vec::new();
        for seq in order {
            window.accept(seq, seq, |at, _| delivered.push(at)).expect("within the window, and once each");
        }
        prop_assert_eq!(delivered, (0..64).collect::<Vec<_>>());
        prop_assert!(window.is_empty());
    }
}
