//! What is owed back to the terminal. A debt is recorded before the write
//! that incurs it and paid newest first on every way out: a return, an
//! error, a panic. Every payment is tried even when one fails.

use std::io::{self, Write};

use parking_lot::Mutex;

/// Something turned on in the terminal that must be turned off again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Debt {
    RawMode,
    AlternateScreen,
    FocusReports,
    BracketedPaste,
    Keyboard,
    Mouse,
    /// The person's window title, pushed on the terminal's own stack.
    Title,
    ColourReports,
    HiddenCursor,
    /// The cursor's shape, set to say what the keys do.
    CursorShape,
    /// A synchronised update that was begun and not ended.
    Frame,
}

impl Debt {
    /// The bytes that pay it. Raw mode is not bytes and is paid apart.
    const fn payment(self) -> &'static str {
        match self {
            Self::RawMode => "",
            Self::AlternateScreen => "\x1b[?1049l",
            Self::FocusReports => "\x1b[?1004l",
            Self::BracketedPaste => "\x1b[?2004l",
            Self::Keyboard => "\x1b[<1u",
            Self::Mouse => "\x1b[?1006l\x1b[?1002l\x1b[?1000l",
            Self::Title => "\x1b[23;0t",
            Self::ColourReports => "\x1b[?2031l",
            Self::HiddenCursor => "\x1b[?25h",
            // The person's own shape, and the cursor shown.
            Self::CursorShape => "\x1b[0 q\x1b[?25h",
            Self::Frame => "\x1b[?2026l",
        }
    }

    /// The bytes that incur it.
    pub const fn charge(self) -> &'static str {
        match self {
            // Incurred with nothing written: raw mode is the terminal
            // driver's, and each frame writes the cursor's shape.
            Self::RawMode | Self::CursorShape => "",
            Self::AlternateScreen => "\x1b[?1049h",
            Self::FocusReports => "\x1b[?1004h",
            Self::BracketedPaste => "\x1b[?2004h",
            // Disambiguate escape codes (1) and report alternate keys (4), so
            // a shifted key says both what was pressed and what it types.
            // Releases (2) are not asked for, so an input method composes.
            Self::Keyboard => "\x1b[>5u",
            Self::Mouse => "\x1b[?1000h\x1b[?1002h\x1b[?1006h",
            Self::Title => "\x1b[22;0t",
            Self::ColourReports => "\x1b[?2031h",
            Self::HiddenCursor => "\x1b[?25l",
            Self::Frame => "\x1b[?2026h",
        }
    }
}

/// The debts of one terminal, oldest first.
#[derive(Debug, Default)]
pub struct Ledger {
    owed: Vec<Debt>,
}

impl Ledger {
    pub const fn new() -> Self {
        Self { owed: Vec::new() }
    }

    pub fn owes(&self, debt: Debt) -> bool {
        self.owed.contains(&debt)
    }

    /// Record `debt`, then write what incurs it. A write that fails wholly
    /// incurred nothing, so the record is taken back.
    pub fn incur(&mut self, debt: Debt, out: &mut impl Write) -> io::Result<()> {
        if self.owes(debt) {
            return Ok(());
        }
        self.owed.push(debt);
        let written = out
            .write_all(debt.charge().as_bytes())
            .and_then(|()| out.flush());
        if written.is_err() {
            self.owed.retain(|owed| *owed != debt);
        }
        written
    }

    /// Record a debt that was incurred by other means (raw mode).
    pub fn record(&mut self, debt: Debt) {
        if !self.owes(debt) {
            self.owed.push(debt);
        }
    }

    /// Pay one debt now, if it is owed.
    pub fn pay(&mut self, debt: Debt, out: &mut impl Write) -> io::Result<()> {
        if !self.owes(debt) {
            return Ok(());
        }
        self.owed.retain(|owed| *owed != debt);
        out.write_all(debt.payment().as_bytes())?;
        out.flush()
    }

    /// Pay everything, newest first. Every payment is tried; the first
    /// failure is what is returned. `cooked` leaves raw mode. A second call
    /// pays nothing.
    pub fn settle(
        &mut self,
        out: &mut impl Write,
        cooked: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<()> {
        let mut first: io::Result<()> = Ok(());
        let mut keep = |result: io::Result<()>| {
            if first.is_ok() {
                first = result;
            }
        };
        let raw = self.owes(Debt::RawMode);
        while let Some(debt) = self.owed.pop() {
            keep(out.write_all(debt.payment().as_bytes()));
        }
        keep(out.flush());
        if raw {
            keep(cooked());
        }
        first
    }
}

/// The ledger of the terminal this process drew on, for the one path that
/// cannot be handed it: a panic.
static OPEN: Mutex<Ledger> = parking_lot::const_mutex(Ledger::new());

/// The process's ledger.
pub fn open() -> &'static Mutex<Ledger> {
    &OPEN
}

/// Give the terminal back, from anywhere. A panic that struck while the
/// ledger was held finds it locked and leaves the settling to the holder's
/// drop.
pub fn restore() {
    if let Some(mut ledger) = OPEN.try_lock() {
        // The terminal may be gone; there is no one left to tell.
        let _ = ledger.settle(&mut io::stdout(), crossterm::terminal::disable_raw_mode);
    }
}

#[cfg(test)]
#[path = "ledger_tests.rs"]
mod tests;
