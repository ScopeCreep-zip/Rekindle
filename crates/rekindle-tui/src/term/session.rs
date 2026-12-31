//! The terminal while the client draws on it: the one writer, what was
//! learned of it, and everything owed back to it.

#[cfg(unix)]
use std::fs::File;
#[cfg(unix)]
use std::io::Read as _;
use std::io::{self, IsTerminal as _, Stdout, Write as _};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::prelude::{Engine as _, BASE64_STANDARD as STANDARD};
use parking_lot::Mutex;
use ratatui::backend::CrosstermBackend;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
#[cfg(unix)]
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::Notify;

#[cfg(unix)]
use crate::a11y::bridge::Bridge;
use crate::a11y::{Asked, Numbered};

#[cfg(unix)]
use super::ask::{exchange, Wire};
use super::ask::{Answered, ASK_COLOURS};
#[cfg(unix)]
use super::caps::{asked, multiplexer};
use super::caps::{Caps, Env, Multiplexer};
use super::follow::{Follow, Tended};
use super::ledger::{self, Debt};
use super::links;
use super::out::{passed, send};
use super::report::{Reporter, TerminalStatus, RESUME_TOKEN};

/// The most text sent to the clipboard through the terminal. Terminals cap
/// the sequence, each at its own length, and none says when it dropped one.
const CLIPBOARD_BYTES: usize = 74_000;
/// The window's name: its title while the client runs, and what its tree
/// calls it. It names nothing of the person's.
pub const WINDOW_TITLE: &str = "Rekindle";
/// The last line of the plain view.
const PLAIN_FOOT: &str = "(Rekindle, plain view. Any key returns.)";

/// What the person asked of the session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub mouse: bool,
    /// What starts this client again ([`super::command`]).
    pub command: Option<Vec<String>>,
}

/// The cursor's shape, which says what the keys do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// Keys are text.
    Bar,
    /// Keys are commands.
    Block,
}

impl Shape {
    const fn sequence(self) -> &'static str {
        match self {
            Self::Bar => "\x1b[6 q",
            Self::Block => "\x1b[2 q",
        }
    }
}

/// What drawing a frame leaves for the terminal to do.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Drawn {
    /// Where the terminal's cursor is left; `None` hides it.
    pub cursor: Option<Position>,
    /// Runs of cells that lead somewhere, each with where.
    pub links: Vec<(Rect, String)>,
}

/// What the client is drawn on: the terminal, or a test's stand-in.
pub trait Display {
    /// Whether `Ctrl+Shift+H` can be told from `Ctrl+H`.
    fn enhanced_keyboard(&self) -> bool;

    /// Whether a paste comes as one, not as keys.
    fn marks_pastes(&self) -> bool;

    /// What is known of the terminal, each fact with its evidence, for the
    /// doctor page. Empty where there is no terminal.
    fn facts(&self) -> Vec<(&'static str, String, String)>;

    /// Draw one frame, shown whole. The cursor has `shape` and is left
    /// where `render` says, hidden when it says nowhere; the regions it
    /// names as links are made links.
    ///
    /// # Errors
    /// The terminal is gone.
    fn draw(
        &mut self,
        shape: Shape,
        render: impl FnOnce(Rect, &mut Buffer) -> Drawn,
    ) -> io::Result<()>;

    /// Draw everything again, for a terminal that lost what it showed.
    ///
    /// # Errors
    /// The terminal is gone.
    fn redraw(&mut self) -> io::Result<()>;

    /// Take the frame just drawn as a tree: its revision, which goes up
    /// when the tree is another, its text form, a node a line, and its
    /// nodes with their numbers.
    fn describe(&mut self, revision: u64, tree: &str, nodes: &[Numbered<'_>]);

    /// What readers of the tree ask for, once. `None` where there is no
    /// one to ask.
    fn requests(&mut self) -> Option<UnboundedReceiver<Asked>>;

    /// Say whether the window has the focus.
    fn window_focused(&mut self, focused: bool);

    /// What is told when the terminal said something that [`Self::tend`]
    /// has to take.
    fn woke(&self) -> Arc<Notify>;

    /// Do what the terminal is owed now: ask it its colours again when
    /// that is due, and report colours that changed. Asking and reporting
    /// are both nothing while nothing changed.
    fn tend(&mut self) -> Tended;

    /// Put `text` on the clipboard through the terminal, for where the
    /// system has none to offer: over SSH, on a console.
    fn copy(&mut self, text: &str) -> Copied;

    /// Leave for the terminal's own screen and write `text` there, each
    /// line whole, so that the terminal's own selection takes it and its
    /// scrollback keeps it. [`Self::back`] returns.
    ///
    /// # Errors
    /// The terminal is gone.
    fn plain(&mut self, text: &str) -> io::Result<()>;

    /// Come back from the terminal's own screen.
    ///
    /// # Errors
    /// The terminal is gone.
    fn back(&mut self) -> io::Result<()>;

    /// Tell the terminal what the client is doing and which session it
    /// shows, by id. What it was told already is not told again. `at` is the
    /// node's time in epoch seconds, which is this machine's: the node is
    /// reached over a local socket.
    fn tell(&mut self, status: TerminalStatus, session: Option<&str>, at: Option<u64>);

    /// The person leaves: take back what [`Self::tell`] told.
    fn leave(&mut self, at: Option<u64>);
}

/// Write a report, for the terminal this client is in: inside tmux that is
/// tmux. One that will not take it changes nothing else.
fn write_report(report: &str) {
    if !report.is_empty() && io::stdout().is_terminal() {
        let _ = send(report);
    }
}

/// What became of a copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Copied {
    /// Sent. No terminal says whether it took it.
    Sent,
    /// Not sent, and why.
    Refused(NotCopied),
    /// There is no terminal to send it through.
    NoClipboard,
}

/// Why a copy was not sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotCopied {
    /// More than a terminal carries in one sequence.
    TooLarge,
    /// The terminal did not take the write.
    Unwritable,
}

/// The controlling terminal, read with a bound.
#[cfg(unix)]
struct Tty {
    file: File,
    opened: Instant,
}

#[cfg(unix)]
impl Wire for Tty {
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.file.write_all(bytes)?;
        self.file.flush()
    }

    fn read(&mut self, wait: Duration) -> io::Result<Vec<u8>> {
        let timeout =
            Timespec::try_from(wait).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        let ready = {
            let mut fds = [PollFd::new(&self.file, PollFlags::IN)];
            poll(&mut fds, Some(&timeout))?
        };
        if ready == 0 {
            return Ok(Vec::new());
        }
        let mut bytes = vec![0; 1024];
        let read = self.file.read(&mut bytes)?;
        bytes.truncate(read);
        Ok(bytes)
    }

    fn elapsed(&self) -> Duration {
        self.opened.elapsed()
    }
}

/// The write that puts `text` on the clipboard, or why there is none.
fn clipboard_write(text: &str, through_tmux: bool) -> Result<String, NotCopied> {
    if text.len() > CLIPBOARD_BYTES {
        return Err(NotCopied::TooLarge);
    }
    let sequence = format!("\x1b]52;c;{}\x07", STANDARD.encode(text));
    Ok(passed(&sequence, through_tmux).into_owned())
}

/// The terminal, open.
pub struct Session {
    terminal: ratatui::Terminal<CrosstermBackend<Stdout>>,
    caps: Caps,
    /// What the person typed while the terminal was being asked.
    pub(super) typed: Vec<u8>,
    pub(super) opened: Instant,
    marks_pastes: bool,
    enhanced_keyboard: bool,
    /// The person asked for the pointer.
    mouse: bool,
    /// What the terminal says of its colours while the client runs.
    pub(super) follow: Arc<Mutex<Follow>>,
    /// Told when what the terminal said leaves something to do.
    pub(super) woke: Arc<Notify>,
    pub(super) resumed: Arc<AtomicBool>,
    #[cfg(unix)]
    pub(super) continued: Option<tokio::task::JoinHandle<()>>,
    /// The cells the last frame marked as links, to take the mark off
    /// those that lead nowhere in the next.
    linked: Vec<Rect>,
    /// The link to the desktop's assistive technology.
    #[cfg(unix)]
    bridge: Bridge,
    /// What it asks for, until the loop takes it.
    asked: Option<UnboundedReceiver<Asked>>,
    /// The shape last written, so a frame writes it only when it changes.
    shape: Option<Shape>,
    reporter: Reporter,
}

impl Session {
    /// Raw mode, the questions, then the modes the answers allow. On an
    /// error everything already turned on is off again.
    pub fn open(options: Options) -> io::Result<Self> {
        let env = Env::of_process(io::stdout().is_terminal());
        let opened = Instant::now();
        crossterm::terminal::enable_raw_mode()?;
        ledger::open().lock().record(Debt::RawMode);
        let opening = Self::opening(&env, options, opened);
        if opening.is_err() {
            ledger::restore();
        }
        opening
    }

    fn opening(env: &Env, options: Options, opened: Instant) -> io::Result<Self> {
        #[cfg(unix)]
        let answer = if asked(env) {
            let file = File::options().read(true).write(true).open("/dev/tty")?;
            let through_tmux = matches!(multiplexer(env), Some((Multiplexer::Tmux, _)));
            exchange(&mut Tty { file, opened }, true, through_tmux)?
        } else {
            Answered::default()
        };
        // A console's answers would arrive through its own reader as
        // keys: it is asked nothing, and everything is known from the
        // environment or not at all.
        #[cfg(not(unix))]
        let answer = Answered::default();
        let caps = Caps::decide(env, &answer);
        let mut out = io::stdout();
        let (marks_pastes, enhanced_keyboard);
        {
            let mut ledger = ledger::open().lock();
            ledger.incur(Debt::AlternateScreen, &mut out)?;
            // The rest makes it better and is not needed: each is tried,
            // and one the terminal will not take is left off.
            let _ = ledger.incur(Debt::Title, &mut out);
            let _ = ledger.incur(Debt::FocusReports, &mut out);
            marks_pastes = ledger.incur(Debt::BracketedPaste, &mut out).is_ok();
            enhanced_keyboard = caps.keyboard.value() == Some(true)
                && ledger.incur(Debt::Keyboard, &mut out).is_ok();
            if caps.colour_reports.value() == Some(true) {
                let _ = ledger.incur(Debt::ColourReports, &mut out);
            }
            if options.mouse {
                let _ = ledger.incur(Debt::Mouse, &mut out);
            }
            ledger.record(Debt::CursorShape);
        }
        // A title the terminal will not take changes nothing else.
        let _ = write!(out, "\x1b]2;{WINDOW_TITLE}\x07").and_then(|()| out.flush());
        let terminal = ratatui::Terminal::new(CrosstermBackend::new(out))?;
        #[cfg(unix)]
        let (bridge, asked) = {
            let (bridge, asked) = Bridge::open();
            (bridge, Some(asked))
        };
        #[cfg(not(unix))]
        let asked = None;
        let follow = Follow::new(caps.colours.value(), opened.elapsed());
        Ok(Self {
            #[cfg(unix)]
            bridge,
            asked,
            follow: Arc::new(Mutex::new(follow)),
            woke: Arc::new(Notify::new()),
            resumed: Arc::new(AtomicBool::new(false)),
            #[cfg(unix)]
            continued: None,
            terminal,
            caps,
            typed: answer.typed,
            opened,
            marks_pastes,
            enhanced_keyboard,
            mouse: options.mouse,
            linked: Vec::new(),
            shape: None,
            reporter: Reporter::new(std::env::var(RESUME_TOKEN).ok(), options.command),
        })
    }

    pub const fn caps(&self) -> &Caps {
        &self.caps
    }

    /// Whether what is meant for the terminal has to pass tmux first.
    const fn in_tmux(&self) -> bool {
        matches!(self.caps.multiplexer, Some((Multiplexer::Tmux, _)))
    }

    /// Time since the session opened, from a clock that never goes back.
    pub fn elapsed(&self) -> Duration {
        self.opened.elapsed()
    }

    /// The terminal's size in cells.
    pub fn size(&self) -> io::Result<Rect> {
        let size = self.terminal.size()?;
        Ok(Rect::new(0, 0, size.width, size.height))
    }
}

impl Display for Session {
    fn enhanced_keyboard(&self) -> bool {
        self.enhanced_keyboard
    }

    fn marks_pastes(&self) -> bool {
        self.marks_pastes
    }

    fn facts(&self) -> Vec<(&'static str, String, String)> {
        self.caps.rows()
    }

    /// One frame, whole or not at all: everything between the first cell
    /// and the last arrives at once on a terminal that can do that. One
    /// that cannot ignores the request, so it is made unless the terminal
    /// said it does not know the mode.
    fn draw(
        &mut self,
        shape: Shape,
        render: impl FnOnce(Rect, &mut Buffer) -> Drawn,
    ) -> io::Result<()> {
        let sync = self.caps.sync.value() != Some(false);
        if sync {
            ledger::open()
                .lock()
                .incur(Debt::Frame, &mut io::stdout())?;
        }
        if self.shape != Some(shape) {
            self.shape = Some(shape);
            io::stdout().write_all(shape.sequence().as_bytes())?;
        }
        let before = std::mem::take(&mut self.linked);
        let mut marks = String::new();
        let mut linked = Vec::new();
        let drawn = self.terminal.draw(|frame| {
            let area = frame.area();
            let drawn = render(area, frame.buffer_mut());
            marks = links::written(&links::runs(frame.buffer_mut(), &drawn.links, &before));
            linked = drawn.links.into_iter().map(|(area, _)| area).collect();
            if let Some(caret) = drawn.cursor {
                frame.set_cursor_position(caret);
            }
        });
        self.linked = linked;
        // The marks go out after the cells they are put on, in the same
        // frame. A terminal that does not know them ignores them.
        let marked = send(&marks);
        let drawn = drawn.and_then(|done| marked.map(|()| done));
        // The frame is ended whatever became of the drawing.
        let ended = if sync {
            ledger::open().lock().pay(Debt::Frame, &mut io::stdout())
        } else {
            Ok(())
        };
        drawn.map(|_| ()).and(ended)
    }

    fn redraw(&mut self) -> io::Result<()> {
        self.shape = None;
        self.terminal.clear()
    }

    #[cfg(unix)]
    fn describe(&mut self, _revision: u64, _tree: &str, nodes: &[Numbered<'_>]) {
        self.bridge.publish(nodes);
    }

    /// No assistive technology is reached from here.
    #[cfg(not(unix))]
    fn describe(&mut self, _revision: u64, _tree: &str, _nodes: &[Numbered<'_>]) {}

    fn requests(&mut self) -> Option<UnboundedReceiver<Asked>> {
        self.asked.take()
    }

    #[cfg(unix)]
    fn window_focused(&mut self, focused: bool) {
        self.bridge.window_focused(focused);
    }

    #[cfg(not(unix))]
    fn window_focused(&mut self, _focused: bool) {}

    fn woke(&self) -> Arc<Notify> {
        Arc::clone(&self.woke)
    }

    fn tend(&mut self) -> Tended {
        if self.resumed.swap(false, Ordering::AcqRel) {
            self.reporter.regained();
        }
        let (ask, tended) = self.follow.lock().tend(self.opened.elapsed());
        if ask {
            // A terminal that does not take the question keeps its colours.
            let _ = send(&passed(ASK_COLOURS, self.in_tmux()));
        }
        tended
    }

    fn copy(&mut self, text: &str) -> Copied {
        if !io::stdout().is_terminal() {
            return Copied::NoClipboard;
        }
        match clipboard_write(text, self.in_tmux()) {
            Ok(sequence) if send(&sequence).is_ok() => Copied::Sent,
            Ok(_) => Copied::Refused(NotCopied::Unwritable),
            Err(refusal) => Copied::Refused(refusal),
        }
    }

    fn plain(&mut self, text: &str) -> io::Result<()> {
        let mut out = io::stdout();
        {
            let mut ledger = ledger::open().lock();
            ledger.pay(Debt::Mouse, &mut out)?;
            ledger.pay(Debt::AlternateScreen, &mut out)?;
        }
        // The terminal is raw: a line ends where we say, and begins at the
        // first column only when told to.
        for line in text.lines() {
            out.write_all(line.as_bytes())?;
            out.write_all(b"\r\n")?;
        }
        out.write_all(PLAIN_FOOT.as_bytes())?;
        out.flush()
    }

    fn back(&mut self) -> io::Result<()> {
        let mut out = io::stdout();
        out.write_all(b"\r\n")?;
        {
            let mut ledger = ledger::open().lock();
            ledger.incur(Debt::AlternateScreen, &mut out)?;
            if self.mouse {
                // Better with it, and not needed.
                let _ = ledger.incur(Debt::Mouse, &mut out);
            }
        }
        self.reporter.regained();
        self.shape = None;
        self.terminal.clear()
    }

    fn tell(&mut self, status: TerminalStatus, session: Option<&str>, at: Option<u64>) {
        write_report(&self.reporter.tell(status, session, std::process::id(), at));
    }

    fn leave(&mut self, at: Option<u64>) {
        write_report(&self.reporter.leave(std::process::id(), at));
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(continued) = self.continued.take() {
            continued.abort();
        }
        ledger::restore();
    }
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
