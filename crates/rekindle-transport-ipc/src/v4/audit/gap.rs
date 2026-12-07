//! The gap of an audit chain: the sequences it waits on.
//!
//! A chain advances one sequence at a time, so what it lacks is the run
//! of sequences from the one it waits on up to the first it holds beyond
//! it: one range, found at the head of the inbound reorder buffer within
//! its window (`AuditReorderBuffer::gap`), so at most [`MAX_GAP_SEQS`]
//! sequences. A chain with more than one run missing asks for the first,
//! and for the next once that is filled.

/// The most sequences one gap spans: the audit reorder window.
pub const MAX_GAP_SEQS: usize = 8192;

/// Why a range is no gap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GapError {
    /// `end` precedes `start`.
    Reversed { start: u64, end: u64 },
    /// The range spans more than [`MAX_GAP_SEQS`] sequences.
    TooLong { start: u64, end: u64 },
}

/// The sequences `start..=end` a chain waits on: at least one, at most
/// [`MAX_GAP_SEQS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gap {
    start: u64,
    end: u64,
}

impl Gap {
    /// The gap `start..=end`.
    ///
    /// # Errors
    ///
    /// `Reversed` or `TooLong`.
    pub fn new(start: u64, end: u64) -> Result<Self, GapError> {
        let span = end.checked_sub(start).ok_or(GapError::Reversed { start, end })?;
        let within = usize::try_from(span).ok().and_then(|span| span.checked_add(1)).is_some_and(|seqs| seqs <= MAX_GAP_SEQS);
        if within { Ok(Self { start, end }) } else { Err(GapError::TooLong { start, end }) }
    }

    /// The first sequence missing: the one the chain waits on.
    #[must_use]
    pub fn start(&self) -> u64 {
        self.start
    }

    /// The last sequence missing.
    #[must_use]
    pub fn end(&self) -> u64 {
        self.end
    }

    /// The missing sequences, in order.
    #[must_use]
    pub fn seqs(&self) -> std::ops::RangeInclusive<u64> {
        self.start..=self.end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gap_is_a_range_of_one_sequence_to_a_window_of_them() {
        let gap = Gap::new(10, 20).unwrap();
        assert_eq!((gap.start(), gap.end(), gap.seqs().count()), (10, 20, 11));
        assert_eq!(Gap::new(7, 7).map(|gap| gap.seqs().collect::<Vec<_>>()), Ok(vec![7]));

        assert_eq!(Gap::new(5, 4), Err(GapError::Reversed { start: 5, end: 4 }));
        let window = u64::try_from(MAX_GAP_SEQS).unwrap();
        assert_eq!(Gap::new(0, window), Err(GapError::TooLong { start: 0, end: window }));
        assert!(Gap::new(0, window - 1).is_ok());
        assert_eq!(Gap::new(0, u64::MAX), Err(GapError::TooLong { start: 0, end: u64::MAX }));
    }
}
