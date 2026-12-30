//! The meanings a cell can carry. A widget names one of these and nothing
//! else: no colour is written outside this module.

use opaline::OpalineColor;

macro_rules! tokens {
    ($( $(#[$doc:meta])* $variant:ident / $field:ident = $name:literal, )+) => {
        /// A meaning that resolves to a colour.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Token {
            $( $(#[$doc])* $variant, )+
        }

        impl Token {
            /// Every token, in declaration order.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            /// The name a theme file and the CSS custom properties use.
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)+
                }
            }
        }

        /// One colour a token, for one theme.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub(super) struct Colours {
            $(pub(super) $field: OpalineColor,)+
        }

        impl Colours {
            pub(super) const fn of(&self, token: Token) -> OpalineColor {
                match token {
                    $(Token::$variant => self.$field,)+
                }
            }
        }
    };
}

tokens! {
    /// What everything sits on. A theme may leave it to the terminal.
    Ground / ground = "ground",
    /// A region one step off the ground: the sidebar.
    Raised / raised = "raised",
    /// Where one types.
    Well / well = "well",
    /// The row the cursor is on.
    CursorRow / cursor_row = "cursor-row",
    /// Text that is read.
    Body / body = "body",
    /// Text beside what is read: a time, a count.
    Muted / muted = "muted",
    /// The faintest text that still reads: a hint, a section name.
    Faint / faint = "faint",
    /// Where you are.
    Accent / accent = "accent",
    /// Look at this.
    Attention / attention = "attention",
    /// What the person wrote themselves.
    Own / own = "own",
    Error / error = "error",
    Warning / warning = "warning",
    Success / success = "success",
    /// A rule or a seam.
    Line / line = "line",
    /// The edge of what has the keyboard.
    Ring / ring = "ring",
    /// The ground under code.
    CodeGround / code_ground = "code-ground",
    /// A value written out in code: a string, a number.
    CodeLiteral / code_literal = "code-literal",
    /// The bar beside a quotation.
    QuoteBar / quote_bar = "quote-bar",
    Link / link = "link",
}

impl Token {
    /// The tokens a theme file states. Every other token is solved from
    /// these ([`super::derive`]), so one file is right on a light and on a
    /// dark ground.
    pub const STATED: &'static [Self] = &[
        Self::Ground,
        Self::Body,
        Self::Muted,
        Self::Accent,
        Self::Attention,
        Self::Own,
        Self::Error,
        Self::Warning,
        Self::Success,
        Self::Line,
        Self::Link,
    ];

    /// Every ground text can land on.
    pub const FILLS: &'static [Self] = &[
        Self::Ground,
        Self::Raised,
        Self::Well,
        Self::CursorRow,
        Self::CodeGround,
    ];

    /// Every token drawn as text.
    pub const TEXTS: &'static [Self] = &[
        Self::Body,
        Self::Muted,
        Self::Faint,
        Self::Accent,
        Self::Attention,
        Self::Own,
        Self::Error,
        Self::Warning,
        Self::Success,
        Self::Link,
        Self::CodeLiteral,
    ];

    /// Every token drawn as a line.
    pub const LINES: &'static [Self] = &[Self::Line, Self::Ring, Self::QuoteBar];
}
