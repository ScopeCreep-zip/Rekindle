use std::collections::VecDeque;
use std::io;
use std::time::Duration;

use super::{batch, exchange, Wire, BACKSTOP};

/// A terminal that records what was written and each wait it was given,
/// and answers from a script. Nothing sleeps: a wait with nothing scripted
/// moves the clock by the whole wait.
#[derive(Default)]
struct Scripted {
    written: Vec<u8>,
    reads: VecDeque<Vec<u8>>,
    waits: Vec<Duration>,
    clock: Duration,
    /// Fail the write, as a closed terminal does.
    closed: bool,
}

impl Scripted {
    fn says(reads: &[&[u8]]) -> Self {
        Self {
            reads: reads.iter().map(|read| read.to_vec()).collect(),
            ..Self::default()
        }
    }
}

impl Wire for Scripted {
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        if self.closed {
            return Err(io::Error::from(io::ErrorKind::BrokenPipe));
        }
        self.written.extend_from_slice(bytes);
        Ok(())
    }

    fn read(&mut self, wait: Duration) -> io::Result<Vec<u8>> {
        self.waits.push(wait);
        if let Some(bytes) = self.reads.pop_front() {
            self.clock += Duration::from_millis(5);
            Ok(bytes)
        } else {
            self.clock += wait;
            Ok(Vec::new())
        }
    }

    fn elapsed(&self) -> Duration {
        self.clock
    }
}

const ANSWERED: &[u8] = b"\x1b]10;rgb:c5c5/c8c8/c6c6\x07\x1b]11;rgb:1d1d/1f1f/2121\x07\x1b[?62c";

#[test]
fn a_terminal_that_is_not_to_be_asked_is_never_written_to() {
    let mut wire = Scripted::says(&[ANSWERED]);
    let answer = exchange(&mut wire, false, false).expect("refusing to ask cannot fail");
    assert_eq!(answer.background, None);
    assert!(wire.written.is_empty(), "not one byte goes out");
    assert!(wire.waits.is_empty(), "and nothing is waited for");
}

#[test]
fn the_batch_is_one_write_ending_in_the_fence() {
    let mut wire = Scripted::says(&[ANSWERED]);
    let answer = exchange(&mut wire, true, false).expect("answered");
    assert_eq!(wire.written, batch(false).as_bytes());
    assert!(wire.written.ends_with(b"\x1b[c"));
    assert!(wire.written.starts_with(b"\x1b]10;?\x07"));
    assert_eq!(answer.foreground, Some([0xc5, 0xc8, 0xc6]));
    assert_eq!(answer.background, Some([0x1d, 0x1f, 0x21]));
    assert!(answer.fenced);
    assert_eq!(wire.waits.len(), 1, "the fence ends the wait at once");
}

#[test]
fn a_silent_terminal_is_waited_on_for_one_second_and_no_longer() {
    let mut wire = Scripted::default();
    let answer = exchange(&mut wire, true, false).expect("silence is an answer");
    assert!(!answer.fenced);
    assert_eq!(wire.waits.len(), 1, "one bounded wait: {:?}", wire.waits);
    // Against the literal second, not against the constant it came from.
    assert_eq!(wire.waits[0], Duration::from_secs(1));
    assert_eq!(BACKSTOP, Duration::from_secs(1));
}

#[test]
fn a_terminal_that_trickles_is_still_held_to_the_second() {
    // A byte of typing every read and never a fence.
    let trickle: Vec<&[u8]> = std::iter::repeat_n(b"x".as_slice(), 500).collect();
    let mut wire = Scripted::says(&trickle);
    let answer = exchange(&mut wire, true, false).expect("bounded");
    assert!(!answer.fenced);
    assert!(
        wire.clock <= Duration::from_millis(1005),
        "{:?}",
        wire.clock
    );
    assert_eq!(answer.typed.len(), wire.waits.len());
    let total: Duration = wire.waits.iter().copied().max().unwrap_or_default();
    assert!(total <= Duration::from_secs(1));
}

#[test]
fn typing_during_the_exchange_is_kept_for_the_event_loop() {
    let mut wire = Scripted::says(&[b"q", &ANSWERED[..20], &ANSWERED[20..]]);
    let answer = exchange(&mut wire, true, false).expect("answered");
    assert_eq!(answer.typed, b"q");
    assert_eq!(answer.background, Some([0x1d, 0x1f, 0x21]));
    assert!(answer.fenced);
}

#[test]
fn a_terminal_that_sends_only_typing_keeps_all_of_it() {
    let mut wire = Scripted::says(&[b"hello\x1b[A", b"\x1b]11;rgb:00"]);
    let answer = exchange(&mut wire, true, false).expect("bounded");
    assert!(!answer.fenced);
    assert_eq!(answer.typed, b"hello\x1b[A\x1b]11;rgb:00");
}

#[test]
fn the_probe_is_believed_only_when_it_comes_back_whole() {
    let held = exchange(
        &mut Scripted::says(&[b"\x1bP1$r0;48:2::1:2:3m\x1b\\\x1b[?62c"]),
        true,
        false,
    )
    .expect("answered");
    assert!(held.rgb);
    let other = exchange(
        &mut Scripted::says(&[b"\x1bP1$r0;48:5:16m\x1b\\\x1b[?62c"]),
        true,
        false,
    )
    .expect("answered");
    assert!(!other.rgb);
}

#[test]
fn inside_tmux_each_question_is_wrapped_and_the_fence_is_not() {
    let wrapped = batch(true);
    assert!(wrapped.starts_with("\x1bPtmux;\x1b\x1b]10;?"));
    assert!(wrapped.ends_with("\x1b\\\x1b[c"));
    assert_eq!(wrapped.matches("\x1bPtmux;").count(), 6);
}

#[test]
fn a_closed_terminal_is_an_error_and_nothing_is_waited_for() {
    let mut wire = Scripted {
        closed: true,
        ..Scripted::default()
    };
    assert!(exchange(&mut wire, true, false).is_err());
    assert_eq!(wire.waits, [], "nothing is waited for on a closed wire");
}
