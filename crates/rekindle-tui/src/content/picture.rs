//! A picture as cells: decoded by the one limited decoder, scaled to the
//! room it has, two pixels a cell, one above the other. Decoding and
//! scaling are work for a thread beside the loop; drawing reads what they
//! left.

use rekindle_image::{decode_limited, DecodeLimits, Frames, ImageError, ImageKind};

/// The largest file read as a picture.
pub const MOST_BYTES: u64 = 16 * 1024 * 1024;

/// The most rows of cells a picture takes in a message.
pub const MOST_ROWS: u16 = 16;

/// What one decode may cost. A picture past these is said to be too large
/// and is not drawn.
const LIMITS: DecodeLimits = DecodeLimits {
    max_width: 8192,
    max_height: 8192,
    max_pixels: 40_000_000,
    max_alloc: 256 * 1024 * 1024,
    frames: Frames::First,
};

/// A picture scaled to cells. Each cell shows two pixels: its upper half
/// and its lower.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    columns: u16,
    rows: u16,
    /// `columns` across and twice `rows` down, a row at a time.
    pixels: Vec<[u8; 3]>,
}

/// A picture's pixels are someone's: only its size is printed.
impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Picture")
            .field("columns", &self.columns)
            .field("rows", &self.rows)
            .finish_non_exhaustive()
    }
}

/// The kind a file's type names, when it is one that is decoded.
#[must_use]
pub fn kind_of_type(mime: &str) -> Option<ImageKind> {
    match mime {
        "image/png" => Some(ImageKind::Png),
        "image/jpeg" | "image/jpg" => Some(ImageKind::Jpeg),
        "image/gif" => Some(ImageKind::Gif),
        _ => None,
    }
}

/// The cells a picture of `width` by `height` pixels takes in at most
/// `room` columns and [`MOST_ROWS`] rows: its shape kept, a cell being two
/// pixels tall, never made larger than it is, never less than one cell.
#[must_use]
pub fn cells_for((width, height): (u32, u32), room: u16) -> (u16, u16) {
    let (width, height) = (u64::from(width.max(1)), u64::from(height.max(1)));
    let (room, most_rows) = (u64::from(room.max(1)), u64::from(MOST_ROWS));
    // The widest it may be, then as narrow as its height allows.
    let mut columns = width.min(room);
    let rows_at = |columns: u64| (columns * height).div_ceil(width * 2).max(1);
    if rows_at(columns) > most_rows {
        columns = (most_rows * 2 * width / height).clamp(1, room);
    }
    let rows = rows_at(columns).min(most_rows);
    (
        u16::try_from(columns).unwrap_or(u16::MAX),
        u16::try_from(rows).unwrap_or(MOST_ROWS),
    )
}

impl Picture {
    /// Decode `bytes`, declared to be `kind`, and scale it into at most
    /// `room` columns. Where it is not opaque it is shown over `ground`.
    ///
    /// # Errors
    /// The bytes are not the kind declared, are past the limits, or do not
    /// decode.
    pub fn decode(
        bytes: &[u8],
        kind: ImageKind,
        room: u16,
        ground: [u8; 3],
    ) -> Result<Self, ImageError> {
        let image = decode_limited(bytes, kind, &LIMITS)?
            .into_first()
            .to_rgba8();
        let (width, height) = image.dimensions();
        let (columns, rows) = cells_for((width, height), room);
        let (across, down) = (u32::from(columns), u32::from(rows) * 2);
        let mut pixels = Vec::with_capacity(usize::from(columns) * usize::from(rows) * 2);
        for y in 0..down {
            for x in 0..across {
                // The source pixels this one covers: at least one.
                let span = |at: u32, of: u32, size: u32| {
                    let from = u64::from(at) * u64::from(size) / u64::from(of);
                    let to = (u64::from(at) + 1) * u64::from(size) / u64::from(of);
                    let from = u32::try_from(from).unwrap_or(size.saturating_sub(1));
                    let to = u32::try_from(to).unwrap_or(size);
                    from.min(size.saturating_sub(1))..to.clamp(from + 1, size.max(from + 1))
                };
                let mut sum = [0u64; 3];
                let mut count = 0u64;
                for source_y in span(y, down, height) {
                    for source_x in span(x, across, width) {
                        let Some(pixel) = image.get_pixel_checked(source_x, source_y) else {
                            continue;
                        };
                        let [red, green, blue, alpha] = pixel.0;
                        let alpha = u64::from(alpha);
                        for (at, (colour, under)) in
                            [red, green, blue].into_iter().zip(ground).enumerate()
                        {
                            sum[at] += (u64::from(colour) * alpha
                                + u64::from(under) * (255 - alpha))
                                / 255;
                        }
                        count += 1;
                    }
                }
                let count = count.max(1);
                pixels.push(sum.map(|part| u8::try_from(part / count).unwrap_or(u8::MAX)));
            }
        }
        Ok(Self {
            columns,
            rows,
            pixels,
        })
    }

    /// Columns, then rows, of cells.
    #[must_use]
    pub const fn cells(&self) -> (u16, u16) {
        (self.columns, self.rows)
    }

    /// The upper and the lower pixel of every cell of row `row`, left to
    /// right. Empty past the last row.
    pub fn row(&self, row: u16) -> impl Iterator<Item = ([u8; 3], [u8; 3])> + '_ {
        let across = usize::from(self.columns);
        let upper = usize::from(row) * 2 * across;
        let pair = move |column: usize| {
            let above = self.pixels.get(upper + column)?;
            let below = self.pixels.get(upper + across + column)?;
            Some((*above, *below))
        };
        (0..if row < self.rows { across } else { 0 }).filter_map(pair)
    }
}

#[cfg(test)]
#[path = "picture_tests.rs"]
mod tests;
