//! The terminal: what is turned on in it, and turning all of it off again in
//! reverse, however the client ends.

use std::io::{self, Stdout, Write};
use std::process::Stdio;

use crossterm::cursor::{SetCursorStyle, Show};
use crossterm::event::{
    DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste,
    EnableFocusChange, EnableMouseCapture, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
    PushKeyboardEnhancementFlags,
};
use crossterm::terminal::{
    self, BeginSynchronizedUpdate, EndSynchronizedUpdate, EnterAlternateScreen,
    LeaveAlternateScreen, SetTitle,
};
use crossterm::{execute, queue};
use parking_lot::Mutex;
use ratatui::backend::CrosstermBackend;
use ratatui::Frame;
use rekindle_workspace::layout::Side;
use tokio::process::Command;

use crate::input::mode::Mode;

/// One thing turned on in the terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Turned {
    Raw,
    AlternateScreen,
    FocusReports,
    BracketedPaste,
    Keyboard,
    Mouse,
}

impl Turned {
    fn on(self, out: &mut impl Write) -> io::Result<()> {
        match self {
            Self::Raw => terminal::enable_raw_mode(),
            Self::AlternateScreen => execute!(out, EnterAlternateScreen),
            Self::FocusReports => execute!(out, EnableFocusChange),
            Self::BracketedPaste => execute!(out, EnableBracketedPaste),
            Self::Keyboard => execute!(
                out,
                PushKeyboardEnhancementFlags(
                    KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                        | KeyboardEnhancementFlags::REPORT_ALTERNATE_KEYS
                )
            ),
            Self::Mouse => execute!(out, EnableMouseCapture),
        }
    }

    fn off(self, out: &mut impl Write) -> io::Result<()> {
        match self {
            Self::Raw => terminal::disable_raw_mode(),
            Self::AlternateScreen => execute!(out, LeaveAlternateScreen),
            Self::FocusReports => execute!(out, DisableFocusChange),
            Self::BracketedPaste => execute!(out, DisableBracketedPaste),
            Self::Keyboard => execute!(out, PopKeyboardEnhancementFlags),
            Self::Mouse => execute!(out, DisableMouseCapture),
        }
    }
}

/// What is on now, in the order it was turned on. The panic hook reads it
/// too, so it cannot live in [`Terminal`].
static TURNED_ON: Mutex<Vec<Turned>> = Mutex::new(Vec::new());

/// Turn off everything that is on, the last first. Each step is tried even
/// when one before it failed. Calling this again does nothing.
pub fn restore() {
    let turned = std::mem::take(&mut *TURNED_ON.lock());
    if turned.is_empty() {
        return;
    }
    let mut out = io::stdout();
    // Nothing is left to report a failure to.
    let _ = queue!(out, SetCursorStyle::DefaultUserShape, Show);
    for turned in turned.into_iter().rev() {
        let _ = turned.off(&mut out);
    }
    let _ = out.flush();
}

/// What the client is drawn on.
pub trait Display {
    /// Whether `Ctrl+Shift+H` can be told from `Ctrl+H`.
    fn enhanced_keyboard(&self) -> bool;

    /// Whether a paste comes as one, not as keys.
    fn marks_pastes(&self) -> bool;

    /// Draw one frame, shown whole. The cursor has the shape of `mode`.
    ///
    /// # Errors
    /// The terminal is gone.
    fn draw(&mut self, mode: Mode, render: impl FnOnce(&mut Frame<'_>)) -> io::Result<()>;

    /// Draw everything again, for a terminal that lost what it showed.
    ///
    /// # Errors
    /// The terminal is gone.
    fn redraw(&mut self) -> io::Result<()>;

    /// Name the window. The name must hold nothing private: it stays in the
    /// terminal's own history.
    fn title(&self, title: &str);
}

/// The user's terminal while the client runs.
pub struct Terminal {
    screen: ratatui::Terminal<CrosstermBackend<Stdout>>,
    enhanced_keyboard: bool,
    marks_pastes: bool,
    shape: Option<Mode>,
}

impl Terminal {
    /// Take over the terminal.
    ///
    /// # Errors
    /// It cannot be taken over. What was turned on is off again.
    pub fn enter(mouse: bool) -> io::Result<Self> {
        Self::take_over(mouse).inspect_err(|_| restore())
    }

    fn take_over(mouse: bool) -> io::Result<Self> {
        turn_on(Turned::Raw)?;
        turn_on(Turned::AlternateScreen)?;
        // The rest makes it better and is not needed.
        let _ = turn_on(Turned::FocusReports);
        let marks_pastes = turn_on(Turned::BracketedPaste).is_ok();
        let enhanced_keyboard = keyboard_is_enhanced() && turn_on(Turned::Keyboard).is_ok();
        if mouse {
            let _ = turn_on(Turned::Mouse);
        }
        Ok(Self {
            screen: ratatui::Terminal::new(CrosstermBackend::new(io::stdout()))?,
            enhanced_keyboard,
            marks_pastes,
            shape: None,
        })
    }
}

impl Display for Terminal {
    fn enhanced_keyboard(&self) -> bool {
        self.enhanced_keyboard
    }

    fn marks_pastes(&self) -> bool {
        self.marks_pastes
    }

    fn draw(&mut self, mode: Mode, render: impl FnOnce(&mut Frame<'_>)) -> io::Result<()> {
        queue!(io::stdout(), BeginSynchronizedUpdate)?;
        if self.shape != Some(mode) {
            self.shape = Some(mode);
            queue!(
                io::stdout(),
                match mode {
                    Mode::Insert => SetCursorStyle::SteadyBar,
                    Mode::Normal | Mode::Select | Mode::Window => SetCursorStyle::SteadyBlock,
                }
            )?;
        }
        let drawn = self.screen.draw(render).map(drop);
        execute!(io::stdout(), EndSynchronizedUpdate)?;
        drawn
    }

    fn redraw(&mut self) -> io::Result<()> {
        self.screen.clear()
    }

    fn title(&self, title: &str) {
        let _ = execute!(io::stdout(), SetTitle(title));
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        restore();
    }
}

fn turn_on(turned: Turned) -> io::Result<()> {
    // Recorded first: half of it may be on when it fails.
    let mut on = TURNED_ON.lock();
    on.push(turned);
    let result = turned.on(&mut io::stdout());
    if result.is_err() {
        on.pop();
    }
    result
}

/// VS Code's terminal under WSL says yes and then loses keys.
fn keyboard_is_enhanced() -> bool {
    let is_set = |name: &str| std::env::var_os(name).is_some();
    let code_in_wsl = is_set("WSL_DISTRO_NAME")
        && std::env::var_os("TERM_PROGRAM").is_some_and(|program| program == "vscode");
    !code_in_wsl && matches!(terminal::supports_keyboard_enhancement(), Ok(true))
}

/// The tmux pane this client runs in, if it does.
#[must_use]
pub fn tmux_pane() -> Option<String> {
    std::env::var_os("TMUX")?;
    std::env::var("TMUX_PANE").ok()
}

/// What tmux is told when a move goes past our last pane: go on that way from
/// the pane we are in, unless it is zoomed or is the last one there itself.
#[must_use]
fn tmux_move(pane: &str, side: Side) -> [String; 7] {
    let (flag, edge) = match side {
        Side::Left => ("-L", "left"),
        Side::Down => ("-D", "bottom"),
        Side::Up => ("-U", "top"),
        Side::Right => ("-R", "right"),
    };
    [
        "if-shell".into(),
        "-F".into(),
        "-t".into(),
        pane.into(),
        format!("#{{||:#{{window_zoomed_flag}},#{{pane_at_{edge}}}}}"),
        String::new(),
        format!("select-pane -t {pane} {flag}"),
    ]
}

/// Hand a move to tmux. Whether it moves is its business. The runtime reaps
/// the child.
pub fn hand_over(pane: &str, side: Side) {
    let _ = Command::new("tmux")
        .args(tmux_move(pane, side))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

#[cfg(test)]
#[path = "terminal_tests.rs"]
mod tests;
