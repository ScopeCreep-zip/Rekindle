use std::cell::Cell;
use std::io::{self, Write};

use super::{Debt, Ledger};

/// A writer that fails the writes whose number it is told to.
#[derive(Default)]
struct Failing {
    written: Vec<u8>,
    writes: usize,
    fail: Vec<usize>,
}

impl Write for Failing {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.writes += 1;
        if self.fail.contains(&self.writes) {
            return Err(io::Error::from(io::ErrorKind::BrokenPipe));
        }
        self.written.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn text(out: &Failing) -> String {
    String::from_utf8_lossy(&out.written).into_owned()
}

#[test]
fn debts_are_paid_newest_first() {
    let mut out = Failing::default();
    let mut ledger = Ledger::new();
    ledger.record(Debt::RawMode);
    for debt in [Debt::AlternateScreen, Debt::Mouse, Debt::BracketedPaste] {
        ledger.incur(debt, &mut out).expect("written");
    }
    out.written.clear();
    let cooked = Cell::new(false);
    ledger
        .settle(&mut out, || {
            cooked.set(true);
            Ok(())
        })
        .expect("paid");
    let paid = text(&out);
    let at = |needle: &str| paid.find(needle).unwrap_or(usize::MAX);
    assert!(at("\x1b[?2004l") < at("\x1b[?1000l"), "{paid:?}");
    assert!(at("\x1b[?1000l") < at("\x1b[?1049l"), "{paid:?}");
    assert!(cooked.get(), "raw mode is left last");
}

#[test]
fn a_failing_writer_still_has_every_payment_tried() {
    let mut ledger = Ledger::new();
    let mut out = Failing::default();
    ledger.record(Debt::RawMode);
    for debt in [Debt::AlternateScreen, Debt::Mouse, Debt::HiddenCursor] {
        ledger.incur(debt, &mut out).expect("written");
    }
    // The first payment fails; the two after it are still written.
    let mut out = Failing {
        fail: vec![1],
        ..Failing::default()
    };
    let cooked = Cell::new(false);
    let settled = ledger.settle(&mut out, || {
        cooked.set(true);
        Ok(())
    });
    assert!(settled.is_err(), "the first failure is reported");
    assert_eq!(out.writes, 3);
    assert!(text(&out).contains("\x1b[?1049l"));
    assert!(cooked.get(), "raw mode is left even so");
}

#[test]
fn settling_twice_pays_nothing_the_second_time() {
    let mut ledger = Ledger::new();
    let mut out = Failing::default();
    ledger
        .incur(Debt::AlternateScreen, &mut out)
        .expect("written");
    ledger.settle(&mut out, || Ok(())).expect("paid");
    let mut again = Failing::default();
    let cooked = Cell::new(false);
    ledger
        .settle(&mut again, || {
            cooked.set(true);
            Ok(())
        })
        .expect("nothing to pay");
    assert_eq!(again.written, b"", "nothing is written twice");
    assert!(!cooked.get(), "raw mode was never owed");
}

#[test]
fn a_write_that_failed_incurred_nothing() {
    let mut ledger = Ledger::new();
    let mut out = Failing {
        fail: vec![1],
        ..Failing::default()
    };
    assert!(ledger.incur(Debt::Mouse, &mut out).is_err());
    assert!(!ledger.owes(Debt::Mouse));
    // Incurring what is already owed writes nothing more.
    let mut out = Failing::default();
    ledger.incur(Debt::Mouse, &mut out).expect("written");
    ledger.incur(Debt::Mouse, &mut out).expect("already owed");
    assert_eq!(out.writes, 1);
}

#[test]
fn one_debt_can_be_paid_alone() {
    let mut ledger = Ledger::new();
    let mut out = Failing::default();
    ledger.incur(Debt::Frame, &mut out).expect("begun");
    ledger.pay(Debt::Frame, &mut out).expect("ended");
    assert_eq!(text(&out), "\x1b[?2026h\x1b[?2026l");
    assert!(!ledger.owes(Debt::Frame));
}

/// The private modes that `written` sets or resets with `end`.
fn modes(written: &str, end: char) -> Vec<String> {
    let mut modes: Vec<String> = written
        .split("\x1b[?")
        .filter_map(|mode| mode.strip_suffix(end))
        .map(str::to_owned)
        .collect();
    modes.sort();
    modes
}

#[test]
fn everything_written_on_entering_is_undone_on_leaving() {
    for debt in [
        Debt::AlternateScreen,
        Debt::FocusReports,
        Debt::BracketedPaste,
        Debt::Mouse,
        Debt::ColourReports,
        Debt::HiddenCursor,
        Debt::Frame,
    ] {
        let mut ledger = Ledger::new();
        let (mut on, mut off) = (Failing::default(), Failing::default());
        ledger.incur(debt, &mut on).expect("written");
        ledger.pay(debt, &mut off).expect("written");
        // A cursor is hidden with `l` and shown with `h`; every other mode
        // is set with `h` and reset with `l`.
        let (set, reset) = if debt == Debt::HiddenCursor {
            ('l', 'h')
        } else {
            ('h', 'l')
        };
        let turned_on = modes(&text(&on), set);
        assert_eq!(turned_on, modes(&text(&off), reset), "{debt:?}");
        assert!(!turned_on.is_empty(), "{debt:?}");
    }
    // The two stacks: what is pushed is popped.
    for (debt, push, pop) in [
        (Debt::Title, "\x1b[22;0t", "\x1b[23;0t"),
        (Debt::Keyboard, "\x1b[>5u", "\x1b[<1u"),
    ] {
        let mut ledger = Ledger::new();
        let mut out = Failing::default();
        ledger.incur(debt, &mut out).expect("written");
        ledger.pay(debt, &mut out).expect("written");
        assert_eq!(text(&out), format!("{push}{pop}"), "{debt:?}");
    }
}

#[test]
fn key_releases_are_never_asked_for() {
    // Flags 1 and 4 disambiguate and report alternate keys; flag 2 would
    // report releases and stop an input method composing.
    assert_eq!(Debt::Keyboard.charge(), "\x1b[>5u");
    let flags: u8 = 5;
    assert_eq!(flags & 2, 0);
}
