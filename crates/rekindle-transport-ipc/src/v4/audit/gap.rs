//! The missing-frame bitmap of an audit gap.
//!
//! A gap is found at the head of the inbound reorder buffer, within its
//! window (`AuditReorderBuffer::gap`), so it spans at most [`MAX_GAP_SEQS`]
//! sequences. [`MissingBitmap`] holds only gaps within that bound: every
//! value has a bitmap and a missing count the wire can carry.

/// The most sequences one gap spans: the audit reorder window.
pub const MAX_GAP_SEQS: usize = 8192;

/// Why a gap bitmap was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GapError {
    /// `end` precedes `start`.
    Reversed { start: u64, end: u64 },
    /// The gap spans more than [`MAX_GAP_SEQS`] sequences.
    TooLong { start: u64, end: u64 },
    /// The bitmap is not exactly one bit per sequence, rounded up to whole
    /// bytes, with no bit set beyond the gap.
    Bits,
}

/// The sequences `start..=end` of a gap, each marked missing or not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingBitmap {
    start: u64,
    end: u64,
    bits: Vec<u8>,
}

impl MissingBitmap {
    /// The number of sequences `start..=end`, within the bound.
    fn span(start: u64, end: u64) -> Result<usize, GapError> {
        let span = end.checked_sub(start).ok_or(GapError::Reversed { start, end })?;
        usize::try_from(span)
            .ok()
            .and_then(|span| span.checked_add(1))
            .filter(|seqs| *seqs <= MAX_GAP_SEQS)
            .ok_or(GapError::TooLong { start, end })
    }

    /// Every sequence `start..=end` missing.
    ///
    /// # Errors
    ///
    /// `Reversed` or `TooLong`.
    pub fn all_missing(start: u64, end: u64) -> Result<Self, GapError> {
        let seqs = Self::span(start, end)?;
        let mut bits = vec![0xFF; seqs.div_ceil(8)];
        if let (Some(last), tail @ 1..) = (bits.last_mut(), seqs % 8) {
            *last = (1u8 << tail) - 1;
        }
        Ok(Self { start, end, bits })
    }

    /// The gap `start..=end` with `bits`, as the wire carries it.
    ///
    /// # Errors
    ///
    /// `Reversed`, `TooLong`, or `Bits`.
    pub fn from_bytes(start: u64, end: u64, bits: &[u8]) -> Result<Self, GapError> {
        let seqs = Self::span(start, end)?;
        let tail = seqs % 8;
        let beyond = match (bits.last(), tail) {
            (Some(last), 1..) => last >> tail != 0,
            _ => false,
        };
        if bits.len() != seqs.div_ceil(8) || beyond {
            return Err(GapError::Bits);
        }
        Ok(Self { start, end, bits: bits.to_vec() })
    }

    #[must_use]
    pub fn start(&self) -> u64 {
        self.start
    }

    #[must_use]
    pub fn end(&self) -> u64 {
        self.end
    }

    #[must_use]
    pub fn is_missing(&self, seq: u64) -> bool {
        seq.checked_sub(self.start)
            .filter(|_| seq <= self.end)
            .and_then(|offset| usize::try_from(offset).ok())
            .is_some_and(|offset| self.bits[offset / 8] & (1 << (offset % 8)) != 0)
    }

    /// The missing sequences, in order.
    pub fn missing_seqs(&self) -> impl Iterator<Item = u64> + '_ {
        (self.start..=self.end).filter(|seq| self.is_missing(*seq))
    }

    /// The bitmap: bit `i % 8` of byte `i / 8` marks sequence `start + i`.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.bits
    }

    /// The bitmap's length in bytes, at most `MAX_GAP_SEQS / 8`.
    #[must_use]
    pub fn byte_len(&self) -> u32 {
        u32::try_from(self.bits.len()).expect("a gap bitmap is at most MAX_GAP_SEQS / 8 bytes")
    }

    /// The missing sequences' count, at most `MAX_GAP_SEQS`.
    #[must_use]
    pub fn missing_count(&self) -> u32 {
        self.bits.iter().map(|byte| byte.count_ones()).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_missing_marks_exactly_the_gap() {
        let gap = MissingBitmap::all_missing(10, 20).unwrap();
        assert_eq!(gap.missing_seqs().collect::<Vec<_>>(), (10..=20).collect::<Vec<_>>());
        assert_eq!(gap.missing_count(), 11);
        assert_eq!(gap.as_bytes(), [0xFF, 0b0000_0111]);
        assert!(!gap.is_missing(9) && !gap.is_missing(21));
    }

    #[test]
    fn a_gap_beyond_the_window_or_with_stray_bits_is_refused() {
        assert_eq!(MissingBitmap::all_missing(5, 4), Err(GapError::Reversed { start: 5, end: 4 }));
        let end = u64::try_from(MAX_GAP_SEQS).unwrap();
        assert_eq!(MissingBitmap::all_missing(0, end), Err(GapError::TooLong { start: 0, end }));
        assert!(MissingBitmap::all_missing(0, end - 1).is_ok());
        assert_eq!(MissingBitmap::from_bytes(0, 2, &[0b0000_1000]), Err(GapError::Bits));
        assert_eq!(MissingBitmap::from_bytes(0, 2, &[0, 0]), Err(GapError::Bits));
        assert!(MissingBitmap::from_bytes(0, 2, &[0b0000_0101]).is_ok());
    }
}
