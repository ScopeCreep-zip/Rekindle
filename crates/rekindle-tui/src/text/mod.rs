//! Text as cells: the one place text is made safe, measured, cut and
//! wrapped. Layout, cutting, wrapping and painting agree because they ask
//! here.

mod cut;
mod safe;
mod wrap;

use unicode_width::UnicodeWidthStr;

pub use cut::{cut, Keep};
pub use safe::Safe;
pub use wrap::{wrap, Wrap};

/// A count of terminal cells. Not bytes, not characters, not clusters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Cells(pub u16);

impl Cells {
    pub const ZERO: Self = Self(0);

    pub const fn saturating_sub(self, other: Self) -> Self {
        Self(self.0.saturating_sub(other.0))
    }

    pub const fn saturating_add(self, other: Self) -> Self {
        Self(self.0.saturating_add(other.0))
    }
}

impl From<Cells> for usize {
    fn from(cells: Cells) -> Self {
        Self::from(cells.0)
    }
}

/// The cells `run` takes on one line, measured as a whole: joined
/// characters are not always as wide as their parts.
pub fn width(run: &str) -> Cells {
    Cells(u16::try_from(UnicodeWidthStr::width(run)).unwrap_or(u16::MAX))
}

/// The same as a number to add up.
pub fn columns(run: &str) -> usize {
    usize::from(width(run))
}

#[cfg(test)]
#[path = "text_tests.rs"]
mod tests;
