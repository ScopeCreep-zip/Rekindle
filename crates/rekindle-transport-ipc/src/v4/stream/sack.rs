//! Selective acknowledgement bitmaps: bit `i` of the bitmap marks chunk
//! `cumulative_through + 1 + i` held, `i` counting from the low bit of the
//! first byte.

pub struct SackBitmap<'a> {
    cumulative_through: u32,
    bitmap: &'a [u8],
}

impl<'a> SackBitmap<'a> {
    #[must_use]
    pub fn new(cumulative_through: u32, bitmap: &'a [u8]) -> Self {
        Self { cumulative_through, bitmap }
    }

    /// The chunks the bitmap marks, in order. A bit beyond the last
    /// representable chunk index names no chunk.
    pub fn acknowledged_chunks(&self) -> impl Iterator<Item = u32> + '_ {
        let first = u64::from(self.cumulative_through) + 1;
        self.bitmap.iter().enumerate().flat_map(move |(byte_idx, &byte)| {
            (0..8u8).filter(move |bit| byte & (1 << bit) != 0).filter_map(move |bit| {
                let offset = u64::try_from(byte_idx).ok()?.checked_mul(8)?.checked_add(u64::from(bit))?;
                u32::try_from(first.checked_add(offset)?).ok()
            })
        })
    }
}

pub struct SackBuilder {
    cumulative_through: u32,
    received: Vec<u32>,
}

impl SackBuilder {
    #[must_use]
    pub fn new(cumulative_through: u32) -> Self {
        Self {
            cumulative_through,
            received: Vec::new(),
        }
    }

    /// Mark `chunk_index` held; a chunk at or below the cumulative point is
    /// already acknowledged by it.
    pub fn mark_received(&mut self, chunk_index: u32) {
        if chunk_index > self.cumulative_through {
            self.received.push(chunk_index);
        }
    }

    /// The cumulative point and the bitmap marking every held chunk above it.
    #[must_use]
    pub fn build(&self) -> (u32, Vec<u8>) {
        let Some(&max_chunk) = self.received.iter().max() else {
            return (self.cumulative_through, vec![]);
        };
        // Every marked chunk is above the cumulative point, so each offset
        // below is at most `u32::MAX - 1`.
        let offset = |chunk: u32| {
            usize::try_from(chunk - self.cumulative_through - 1).expect("a u32 offset fits usize on every Unix target")
        };
        let mut bitmap = vec![0u8; (offset(max_chunk) + 1).div_ceil(8)];
        for &chunk in &self.received {
            let relative = offset(chunk);
            bitmap[relative / 8] |= 1 << (relative % 8);
        }
        (self.cumulative_through, bitmap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_built_bitmap_names_exactly_the_held_chunks() {
        let mut builder = SackBuilder::new(10);
        for chunk in [9, 11, 13, 20] {
            builder.mark_received(chunk);
        }
        let (through, bitmap) = builder.build();
        let chunks: Vec<u32> = SackBitmap::new(through, &bitmap).acknowledged_chunks().collect();
        assert_eq!(chunks, [11, 13, 20]);
        assert_eq!(SackBuilder::new(3).build(), (3, vec![]));
    }

    #[test]
    fn bits_beyond_the_chunk_index_space_name_nothing() {
        let chunks: Vec<u32> = SackBitmap::new(u32::MAX - 2, &[0xFF]).acknowledged_chunks().collect();
        assert_eq!(chunks, [u32::MAX - 1, u32::MAX]);
    }
}
