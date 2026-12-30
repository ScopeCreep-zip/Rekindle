//! The questions a terminal is asked, once, in one write, before any event
//! is read. The whole exchange is bounded; only replies are consumed.

use std::io;
use std::time::Duration;

use super::reply::{scan, Reply};

/// The terminal's text colour and ground.
pub(super) const ASK_COLOURS: &str = "\x1b]10;?\x07\x1b]11;?\x07";
/// Set a 24-bit ground, ask what rendition is in force, reset. A terminal
/// that holds the colour reports it back.
const RGB_PROBE: &str = "\x1b[0m\x1b[48;2;1;2;3m\x1bP$qm\x1b\\\x1b[0m";
/// The keyboard protocol's flags.
const KEYBOARD: &str = "\x1b[?u";
/// Whether synchronised output (2026) and colour-change reports (2031) are
/// known.
const MODES: &str = "\x1b[?2026$p\x1b[?2031$p";
/// The size of a cell in pixels.
const CELL: &str = "\x1b[16t";
/// The terminal's name and version.
const ASK_VERSION: &str = "\x1b[>q";
/// Primary device attributes. Every terminal answers, so its reply says
/// nothing more is coming.
const FENCE: &str = "\x1b[c";

/// How long the whole exchange may take.
pub const BACKSTOP: Duration = Duration::from_secs(1);

/// A terminal as the exchange needs it: one write, and reads that wait no
/// longer than they are told.
pub trait Wire {
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()>;
    /// Bytes that arrived within `wait`; empty when none did.
    fn read(&mut self, wait: Duration) -> io::Result<Vec<u8>>;
    /// Time since the wire was opened, from a clock that never goes back.
    fn elapsed(&self) -> Duration;
}

/// What the terminal answered.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Answered {
    pub foreground: Option<[u8; 3]>,
    pub background: Option<[u8; 3]>,
    /// It reported the probe's 24-bit ground back.
    pub rgb: bool,
    pub keyboard: bool,
    pub sync: bool,
    pub colour_reports: bool,
    pub cell_pixels: Option<(u16, u16)>,
    pub version: Option<String>,
    /// The fence came back: silence about anything above is an answer.
    pub fenced: bool,
    /// What the person typed while the terminal was being asked.
    pub typed: Vec<u8>,
}

/// Whether a rendition report is the probe's ground and nothing else.
fn holds_probe(rendition: &str) -> bool {
    let colour = rendition.strip_prefix("0;").unwrap_or(rendition);
    matches!(colour, "48:2::1:2:3" | "48:2:1:2:3" | "48;2;1;2;3")
}

impl Answered {
    fn take(&mut self, reply: Reply) {
        match reply {
            Reply::Foreground(rgb) => self.foreground = Some(rgb),
            Reply::Background(rgb) => self.background = Some(rgb),
            Reply::Rendition(rendition) => self.rgb |= holds_probe(&rendition),
            Reply::Keyboard => self.keyboard = true,
            Reply::Mode { mode: 2026, known } => self.sync = known,
            Reply::Mode { mode: 2031, known } => self.colour_reports = known,
            Reply::Mode { .. } | Reply::Graphics | Reply::ColoursChanged => {}
            Reply::CellPixels(width, height) => self.cell_pixels = Some((width, height)),
            Reply::Version(version) => self.version = Some(version),
            Reply::Fence => self.fenced = true,
        }
    }
}

/// The batch as one write. Inside tmux each question is wrapped so that it
/// reaches the terminal and not tmux.
pub fn batch(through_tmux: bool) -> String {
    let questions = [ASK_COLOURS, RGB_PROBE, KEYBOARD, MODES, CELL, ASK_VERSION];
    let mut batch = String::new();
    for question in questions {
        if through_tmux {
            batch.push_str("\x1bPtmux;");
            batch.push_str(&question.replace('\x1b', "\x1b\x1b"));
            batch.push_str("\x1b\\");
        } else {
            batch.push_str(question);
        }
    }
    // The fence is tmux's own to answer: it ends the wait either way.
    batch.push_str(FENCE);
    batch
}

/// Ask `wire` everything and wait for the fence or for [`BACKSTOP`]. With
/// `asked` false nothing is written and nothing is waited for.
pub fn exchange(wire: &mut impl Wire, asked: bool, through_tmux: bool) -> io::Result<Answered> {
    let mut answer = Answered::default();
    if !asked {
        return Ok(answer);
    }
    wire.write_all(batch(through_tmux).as_bytes())?;
    let started = wire.elapsed();
    let mut pending: Vec<u8> = Vec::new();
    while !answer.fenced {
        let spent = wire.elapsed().saturating_sub(started);
        let Some(left) = BACKSTOP.checked_sub(spent).filter(|left| !left.is_zero()) else {
            break;
        };
        let bytes = wire.read(left)?;
        if bytes.is_empty() {
            break;
        }
        pending.extend_from_slice(&bytes);
        let scanned = scan(&pending);
        for reply in scanned.replies {
            answer.take(reply);
        }
        answer.typed.extend_from_slice(&scanned.typed);
        pending.drain(..scanned.taken.min(pending.len()));
    }
    // A sequence that never finished is the person's, whatever it was.
    answer.typed.extend_from_slice(&pending);
    Ok(answer)
}

#[cfg(test)]
#[path = "ask_tests.rs"]
mod tests;
