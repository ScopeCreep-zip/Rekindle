//! Every mark the client draws, each with the form a terminal without the
//! glyph shows. One match holds both, so a mark with no plain form does not
//! compile.

/// A drawn mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Glyph {
    /// The bar in the margin of the row the cursor is on.
    Bar,
    /// Chosen, or unread.
    Selected,
    Unselected,
    /// A task done, and one not.
    Checked,
    Unchecked,
    /// Text was cut here. One cell.
    Cut,
    /// A branch that is closed, and one that is open.
    Folded,
    Open,
    /// A horizontal rule, one cell of it.
    Rule,
    /// The seam between two panes, one cell of it.
    Seam,
    /// One cell of a panel's frame, by which of its four neighbours the
    /// frame goes on to: [`Glyph::UP`], [`Glyph::DOWN`], [`Glyph::LEFT`]
    /// and [`Glyph::RIGHT`] added together. Two that meet at a corner are
    /// rounded; three are a tee and four a cross.
    Joint(u8),
    /// The scroll mark on a seam.
    Thumb,
    /// The bar beside a quotation or a reply's context.
    Quote,
    /// The text caret where the terminal's own is not used.
    Caret,
    /// Between two parts of a path or two hints.
    Dot,
    /// A step of a level, 0 (silent) to 4.
    Level(u8),
    /// Someone silenced: unlike any level, since they may be talking.
    Silenced,
    /// Something awaited, as a still mark.
    Waiting,
    Sent,
    Failed,
    /// The upper half of a cell: with the cell's ground, two pixels of a
    /// picture. A terminal without it shows no picture, and the plain form
    /// is never drawn.
    UpperHalf,
}

impl Glyph {
    /// The frame goes on in the cell above a [`Glyph::Joint`].
    pub const UP: u8 = 1;
    pub const DOWN: u8 = 2;
    pub const LEFT: u8 = 4;
    pub const RIGHT: u8 = 8;
}

/// The marks of one terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Glyphs {
    unicode: bool,
}

impl Glyphs {
    pub const UNICODE: Self = Self { unicode: true };
    pub const ASCII: Self = Self { unicode: false };

    pub const fn is_unicode(self) -> bool {
        self.unicode
    }

    /// The mark as this terminal shows it.
    pub const fn of(self, glyph: Glyph) -> &'static str {
        let (unicode, ascii) = match glyph {
            Glyph::Bar => ("▌", ">"),
            Glyph::Selected => ("●", "*"),
            Glyph::Unselected => ("○", "o"),
            Glyph::Checked => ("☑", "[x]"),
            Glyph::Unchecked => ("☐", "[ ]"),
            Glyph::Cut => ("…", "~"),
            Glyph::Folded => ("▸", "+"),
            Glyph::Open => ("▾", "-"),
            // A joint with a neighbour to one side or both, or with none.
            Glyph::Rule | Glyph::Joint(0 | 4 | 8 | 12 | 16..) => ("─", "-"),
            Glyph::Seam | Glyph::Joint(1..=3) => ("│", "|"),
            Glyph::Joint(10) => ("╭", "+"),
            Glyph::Joint(6) => ("╮", "+"),
            Glyph::Joint(9) => ("╰", "+"),
            Glyph::Joint(5) => ("╯", "+"),
            Glyph::Joint(14) => ("┬", "+"),
            Glyph::Joint(13) => ("┴", "+"),
            Glyph::Joint(11) => ("├", "+"),
            Glyph::Joint(7) => ("┤", "+"),
            Glyph::Joint(15) => ("┼", "+"),
            Glyph::Thumb => ("▐", "#"),
            Glyph::Quote => ("▎", "|"),
            Glyph::Caret => ("▏", "_"),
            Glyph::Dot => ("·", "-"),
            Glyph::Level(0) => ("···", "..."),
            Glyph::Level(1) => ("▁··", "-.."),
            Glyph::Level(2) => ("▁▃·", "--."),
            Glyph::Level(3) => ("▁▃▅", "---"),
            Glyph::Level(_) => ("▃▅▇", "==="),
            Glyph::Silenced => ("╌╌╌", "xxx"),
            Glyph::Waiting => ("◌", "."),
            Glyph::Sent => ("✓", "+"),
            Glyph::Failed => ("✗", "!"),
            Glyph::UpperHalf => ("▀", " "),
        };
        if self.unicode {
            unicode
        } else {
            ascii
        }
    }
}
