//! What has the keys. The mode is at the bottom and cannot be popped; a
//! chord being typed, a key that repeats and everything shown over the panes
//! are layers above it, each owning its own state, so going back finds each
//! as it was left.
//!
//! Nothing here reads a clock or a terminal: the caller passes both in.

use std::time::Duration;

use tokio::time::Instant;

use super::action::{Action, Snapshot};
use super::key::Key;
use super::keymap::{Keymap, Resolved, Start, Table};

/// How long a chord is typed before its menu is drawn. A practised hand
/// never sees it.
pub const MENU_DELAY: Duration = Duration::from_millis(350);

/// The same for the menu itself, before any key of it. Whoever opens it wants
/// to see it; only a chord typed in one go passes without it.
pub const SHEET_DELAY: Duration = Duration::from_millis(100);

/// What `h j k l` move.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    /// Within the pane.
    #[default]
    Normal,
    /// The end of a selection.
    Select,
    /// Nothing: letters are text.
    Insert,
    /// Between panes.
    Window,
}

impl Mode {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Normal => "NORMAL",
            Self::Select => "SELECT",
            Self::Insert => "INSERT",
            Self::Window => "WINDOW",
        }
    }

    const fn table(self) -> Table {
        match self {
            Self::Normal => Table::Normal,
            Self::Select => Table::Select,
            Self::Insert => Table::Insert,
            Self::Window => Table::Window,
        }
    }
}

impl From<Start> for Mode {
    fn from(start: Start) -> Self {
        match start {
            Start::Normal => Self::Normal,
            Start::Insert => Self::Insert,
        }
    }
}

/// Something shown over the panes that takes the keys.
pub trait Overlay {
    /// The keys that work in it.
    fn table(&self) -> Table;

    /// Whether escape closes it. One whose cancelling sends something is
    /// closed only by choosing that.
    fn closes(&self) -> bool {
        true
    }
}

/// A chord being typed, in the table it is looked up in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chord {
    pub table: Table,
    /// Empty when a menu was opened and no key of it typed.
    pub typed: Vec<Key>,
    begun: Instant,
}

impl Chord {
    /// When its menu is drawn. A deeper menu follows at once, so that nobody
    /// waits twice.
    #[must_use]
    pub fn shown_from(&self) -> Instant {
        let delay = if self.is_menu() {
            SHEET_DELAY
        } else {
            MENU_DELAY
        };
        self.begun + delay
    }

    /// The menu was opened and no key of it typed.
    #[must_use]
    pub fn is_menu(&self) -> bool {
        self.table == Table::Menu && self.typed.is_empty()
    }
}

#[derive(Debug)]
enum Layer<O> {
    Chord(Chord),
    /// The last keys of a chord that work alone until another key is typed.
    Repeat(Vec<(Key, Action)>),
    Overlay(O),
}

/// What a key press came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pressed {
    Run(Action),
    /// Go back one level, already done here unless the pane has to do it.
    Went(Back),
    /// A chord goes on, or was left.
    Pending,
    /// It runs nothing here. Where text is taken, it is text.
    Unbound(Key),
}

/// One level that escape goes back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Back {
    CloseLayer,
    EndSelection,
    LeaveInsert,
    LeaveWindow,
    /// The pane stops answering or changing a message.
    CancelReply,
    /// The pane stops showing search results.
    EndSearch,
}

impl Back {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::CloseLayer => "close",
            Self::EndSelection => "end selection",
            Self::LeaveInsert => "stop writing",
            Self::LeaveWindow => "done",
            Self::CancelReply => "cancel reply",
            Self::EndSearch => "end search",
        }
    }
}

/// The mode, and what is over it.
#[derive(Debug)]
pub struct Focus<O> {
    base: Mode,
    over: Vec<Layer<O>>,
    /// What escape closed last, for who opened it.
    left: Option<O>,
    /// Digits typed before a chord: how many times, or which one.
    count: Option<u32>,
    surface_table: Option<Table>,
}

impl<O: Overlay> Focus<O> {
    #[must_use]
    pub const fn new(base: Mode) -> Self {
        Self {
            base,
            over: Vec::new(),
            left: None,
            count: None,
            surface_table: None,
        }
    }

    /// The overlay that going back closed, once.
    pub fn take_left(&mut self) -> Option<O> {
        self.left.take()
    }

    #[must_use]
    pub const fn mode(&self) -> Mode {
        self.base
    }

    /// A nonmodal destination supplies its input grammar below transient layers.
    pub fn surface_table(&mut self, table: Option<Table>) {
        self.surface_table = table;
    }

    /// The table a key is looked up in now.
    #[must_use]
    pub fn table(&self) -> Table {
        match self.over.last() {
            Some(Layer::Chord(chord)) => chord.table,
            Some(Layer::Overlay(overlay)) => overlay.table(),
            Some(Layer::Repeat(_)) | None => self.table_below(self.over.len().saturating_sub(1)),
        }
    }

    /// The table of the topmost overlay under layer `at`, else of the mode.
    fn table_below(&self, at: usize) -> Table {
        self.over[..at]
            .iter()
            .rev()
            .find_map(|layer| match layer {
                Layer::Overlay(overlay) => Some(overlay.table()),
                Layer::Chord(_) | Layer::Repeat(_) => None,
            })
            .unwrap_or_else(|| self.surface_table.unwrap_or(self.base.table()))
    }

    /// The chord being typed, on top of everything.
    #[must_use]
    pub fn chord(&self) -> Option<&Chord> {
        match self.over.last() {
            Some(Layer::Chord(chord)) => Some(chord),
            _ => None,
        }
    }

    /// The keys that repeat the last action, while they do.
    #[must_use]
    pub fn repeating(&self) -> &[(Key, Action)] {
        match self.over.last() {
            Some(Layer::Repeat(keys)) => keys,
            _ => &[],
        }
    }

    /// Everything shown over the panes, the lowest first.
    pub fn overlays(&self) -> impl DoubleEndedIterator<Item = &O> {
        self.over.iter().filter_map(|layer| match layer {
            Layer::Overlay(overlay) => Some(overlay),
            Layer::Chord(_) | Layer::Repeat(_) => None,
        })
    }

    pub fn overlays_mut(&mut self) -> impl DoubleEndedIterator<Item = &mut O> {
        self.over.iter_mut().filter_map(|layer| match layer {
            Layer::Overlay(overlay) => Some(overlay),
            Layer::Chord(_) | Layer::Repeat(_) => None,
        })
    }

    /// The overlay on top, which has the keys.
    pub fn top(&mut self) -> Option<&mut O> {
        self.overlays_mut().next_back()
    }

    /// Show `overlay` over what is there.
    pub fn open(&mut self, overlay: O) {
        self.end_chord();
        self.over.push(Layer::Overlay(overlay));
    }

    /// Open a child surface whose cancellation restores the active chord.
    pub fn open_nested(&mut self, overlay: O) {
        self.over.push(Layer::Overlay(overlay));
    }

    /// Take the topmost overlay away.
    pub fn close(&mut self) -> Option<O> {
        self.end_chord();
        match self.over.pop() {
            Some(Layer::Overlay(overlay)) => Some(overlay),
            _ => None,
        }
    }

    /// Take away every overlay that `gone` names, wherever it is.
    pub fn close_where(&mut self, gone: impl Fn(&O) -> bool) {
        self.over
            .retain(|layer| !matches!(layer, Layer::Overlay(overlay) if gone(overlay)));
    }

    /// Move application-owned surfaces without discarding their unfinished input.
    pub fn take_where(&mut self, take: impl Fn(&O) -> bool) -> Vec<O> {
        let mut taken = Vec::new();
        for layer in std::mem::take(&mut self.over) {
            match layer {
                Layer::Overlay(overlay) if take(&overlay) => taken.push(overlay),
                layer => self.over.push(layer),
            }
        }
        taken
    }

    pub fn enter(&mut self, mode: Mode) {
        self.end_chord();
        self.base = mode;
    }

    /// Another pane has the focus. A selection belonged to the old one, and
    /// with no pane left there is nothing to write into.
    pub fn moved(&mut self, state: &Snapshot) {
        self.end_chord();
        let ends = match self.base {
            Mode::Select => true,
            Mode::Insert => !state.writable,
            Mode::Normal | Mode::Window => false,
        };
        if ends {
            self.base = Mode::Normal;
        }
    }

    /// The one level escape goes back, or `None` at the bottom.
    #[must_use]
    pub fn back(&self, state: &Snapshot) -> Option<Back> {
        match self.over.last() {
            Some(Layer::Overlay(overlay)) if !overlay.closes() => return None,
            Some(_) => return Some(Back::CloseLayer),
            None => {}
        }
        match self.base {
            Mode::Select => Some(Back::EndSelection),
            Mode::Insert => Some(Back::LeaveInsert),
            Mode::Window => Some(Back::LeaveWindow),
            Mode::Normal if state.replying => Some(Back::CancelReply),
            Mode::Normal if state.searching => Some(Back::EndSearch),
            Mode::Normal => None,
        }
    }

    /// Go back one level. The pane does [`Back::CancelReply`] and
    /// [`Back::EndSearch`].
    pub fn go_back(&mut self, state: &Snapshot) -> Option<Back> {
        let back = self.back(state)?;
        match back {
            Back::CloseLayer => {
                if let Some(Layer::Overlay(overlay)) = self.over.pop() {
                    self.left = Some(overlay);
                }
            }
            Back::EndSelection | Back::LeaveInsert | Back::LeaveWindow => self.base = Mode::Normal,
            Back::CancelReply | Back::EndSearch => {}
        }
        Some(back)
    }

    /// Press `key`.
    pub fn press(&mut self, key: Key, keymap: &Keymap, state: &Snapshot, now: Instant) -> Pressed {
        if key == Key::ESC {
            // A count being typed is one level of its own.
            if self.count.take().is_some() && self.chord().is_none() {
                return Pressed::Pending;
            }
            return self.go_back(state).map_or(Pressed::Pending, Pressed::Went);
        }
        if let Some(Layer::Repeat(keys)) = self.over.last() {
            if let Some((_, action)) = keys.iter().find(|(repeats, _)| *repeats == key) {
                return Pressed::Run(*action);
            }
            self.over.pop();
        }
        let Some(Layer::Chord(chord)) = self.over.last_mut() else {
            return self.begin(key, keymap, state, now);
        };
        if key == Key::BACKSPACE {
            if chord.typed.pop().is_none() {
                self.over.pop();
            }
            return Pressed::Pending;
        }
        chord.typed.push(key);
        let (table, typed) = (chord.table, chord.typed.clone());
        match keymap.resolve(table, &typed, state) {
            Resolved::Run(action) => {
                self.over.pop();
                self.run(action, table, &typed, keymap, state, now)
            }
            Resolved::More => Pressed::Pending,
            // The chord is none. Where it was typed in the table that has
            // the keys anyway, its last key is not lost with it: it is taken
            // again by itself, and may begin another chord. A key that ends
            // a menu or one window action is not handed to what is beneath.
            Resolved::Nothing => {
                self.over.pop();
                self.count = None;
                if table == self.table() {
                    self.begin(key, keymap, state, now)
                } else {
                    Pressed::Unbound(key)
                }
            }
        }
    }

    /// Press `key` with no chord open.
    fn begin(&mut self, key: Key, keymap: &Keymap, state: &Snapshot, now: Instant) -> Pressed {
        let table = self.table();
        match keymap.resolve(table, &[key], state) {
            Resolved::Run(action) => self.run(action, table, &[key], keymap, state, now),
            Resolved::More => {
                self.over.push(Layer::Chord(Chord {
                    table,
                    typed: vec![key],
                    begun: now,
                }));
                Pressed::Pending
            }
            // A digit that runs nothing, where digits are not text, is part
            // of a count for what is typed next. A count never begins with 0.
            Resolved::Nothing => match key.digit() {
                Some(digit) if !table.takes_text() && (digit > 0 || self.count.is_some()) => {
                    let count = self.count.unwrap_or(0);
                    self.count = Some(count.saturating_mul(10).saturating_add(digit));
                    Pressed::Pending
                }
                Some(_) | None => {
                    self.count = None;
                    Pressed::Unbound(key)
                }
            },
        }
    }

    /// The count typed before the action that just ran, once. `None` when
    /// none was typed.
    pub fn take_count(&mut self) -> Option<u32> {
        self.count.take()
    }

    /// The count being typed, for the footer.
    #[must_use]
    pub const fn count(&self) -> Option<u32> {
        self.count
    }

    /// `action` was reached by `typed` in `table`. The ones that only change
    /// what has the keys are done here, so each is written once.
    fn run(
        &mut self,
        action: Action,
        table: Table,
        typed: &[Key],
        keymap: &Keymap,
        state: &Snapshot,
        now: Instant,
    ) -> Pressed {
        let opened = match action {
            Action::Escape => return self.go_back(state).map_or(Pressed::Pending, Pressed::Went),
            Action::Menu => Some(Table::Menu),
            Action::Window => Some(Table::Window),
            _ => None,
        };
        if let Some(table) = opened {
            self.over.push(Layer::Chord(Chord {
                table,
                typed: Vec::new(),
                begun: now,
            }));
            return Pressed::Pending;
        }
        // Window mode has the keys already; there is no chord to shorten.
        let from_chord = typed.len() > 1 || (table != self.table());
        if from_chord && !action.repeats().is_empty() {
            let (prefix, _) = typed.split_at(typed.len() - 1);
            let keys = keymap
                .after(table, prefix, state)
                .filter(|(binding, bound)| {
                    binding.keys.len() == typed.len() && action.repeats().contains(bound)
                })
                .filter_map(|(binding, bound)| Some((*binding.keys.last()?, bound)))
                .collect();
            self.over.push(Layer::Repeat(keys));
        }
        Pressed::Run(action)
    }

    fn end_chord(&mut self) {
        self.count = None;
        while matches!(self.over.last(), Some(Layer::Chord(_) | Layer::Repeat(_))) {
            self.over.pop();
        }
    }
}

#[cfg(test)]
#[path = "mode_tests.rs"]
mod tests;
