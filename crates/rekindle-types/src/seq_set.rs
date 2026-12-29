//! A set of stream numbers, held as runs. Numbers are mostly seen in order, so
//! a long history is one run, and what was missed is the space between two.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Numbers of one stream in one epoch. Each run is as long as it can be, so
/// two sets with the same numbers are equal.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<(u64, u64)>", into = "Vec<(u64, u64)>")]
pub struct SeqSet {
    /// First number of a run to its last. No two runs overlap or touch.
    runs: BTreeMap<u64, u64>,
}

/// A stored or received run that is not one: it starts below 1, or ends
/// before it starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("not a run of stream numbers: {first} to {last}")]
pub struct NotARun {
    pub first: u64,
    pub last: u64,
}

impl SeqSet {
    #[must_use]
    pub fn contains(&self, seq: u64) -> bool {
        self.run_at(seq).is_some_and(|(_, last)| last >= seq)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }

    /// Each run, first and last number, in order.
    pub fn runs(&self) -> impl Iterator<Item = (u64, u64)> + '_ {
        self.runs.iter().map(|(first, last)| (*first, *last))
    }

    /// Add every number from `first` to `last`. Returns whether any was new.
    ///
    /// # Errors
    /// They are not a run; nothing is added.
    pub fn insert(&mut self, first: u64, last: u64) -> Result<bool, NotARun> {
        if first == 0 || last < first {
            return Err(NotARun { first, last });
        }
        let (mut start, mut end) = (first, last);
        if let Some((held_first, held_last)) = self.run_at(first) {
            if held_last >= last {
                return Ok(false);
            }
            // It overlaps this run or ends right before it.
            if held_last >= first - 1 {
                start = held_first;
            }
        }
        while let Some((next, next_last)) = self.next_run(start) {
            if next > end.saturating_add(1) {
                break;
            }
            self.runs.remove(&next);
            end = end.max(next_last);
        }
        self.runs.insert(start, end);
        Ok(true)
    }

    /// Take `seq` out. Returns whether it was there.
    pub fn remove(&mut self, seq: u64) -> bool {
        let Some((first, last)) = self.run_at(seq).filter(|(_, last)| *last >= seq) else {
            return false;
        };
        self.runs.remove(&first);
        if first < seq {
            self.runs.insert(first, seq - 1);
        }
        if seq < last {
            self.runs.insert(seq + 1, last);
        }
        true
    }

    /// Add every number of `other`. Returns whether any was new.
    pub fn union(&mut self, other: &Self) -> bool {
        other.runs().fold(false, |grew, (first, last)| {
            // A run of a set is always a run.
            self.insert(first, last).unwrap_or(false) || grew
        })
    }

    /// The last run that starts at or before `seq`.
    fn run_at(&self, seq: u64) -> Option<(u64, u64)> {
        let (first, last) = self.runs.range(..=seq).next_back()?;
        Some((*first, *last))
    }

    /// The first run that starts at or after `seq`.
    fn next_run(&self, seq: u64) -> Option<(u64, u64)> {
        let (first, last) = self.runs.range(seq..).next()?;
        Some((*first, *last))
    }
}

impl TryFrom<Vec<(u64, u64)>> for SeqSet {
    type Error = NotARun;

    fn try_from(runs: Vec<(u64, u64)>) -> Result<Self, NotARun> {
        let mut set = Self::default();
        for (first, last) in runs {
            set.insert(first, last)?;
        }
        Ok(set)
    }
}

impl From<SeqSet> for Vec<(u64, u64)> {
    fn from(set: SeqSet) -> Self {
        set.runs.into_iter().collect()
    }
}

#[cfg(test)]
#[path = "seq_set_tests.rs"]
mod tests;
