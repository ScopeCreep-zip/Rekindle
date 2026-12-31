//! Which action a key runs. A keymap is data: a preset, and the keys the
//! user gave other actions. Reading one finds every mistake in it, names
//! each, and keeps the preset's key there, so a slip locks nobody out.

use std::fmt;

use rekindle_types::config::user::{KeyRules, KeyTables, KeymapPreset};
use serde::Deserialize;

use super::action::{Action, Place, Snapshot};
use super::key::{chord_label, Key};

/// A set of bindings that is active together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Table {
    /// Works everywhere, under the table of the mode.
    Any,
    Normal,
    Select,
    Insert,
    Window,
    /// The key menu.
    Menu,
    /// A list that is searched by typing.
    Picker,
    /// A full-content destination, with explicit search rather than implicit typing.
    Page,
    /// Something shown over the panes that takes no text.
    Overlay,
}

impl Table {
    pub const ALL: [Self; 9] = [
        Self::Any,
        Self::Normal,
        Self::Select,
        Self::Insert,
        Self::Window,
        Self::Menu,
        Self::Picker,
        Self::Page,
        Self::Overlay,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::Normal => "normal",
            Self::Select => "select",
            Self::Insert => "insert",
            Self::Window => "window",
            Self::Menu => "menu",
            Self::Picker => "picker",
            Self::Page => "page",
            Self::Overlay => "overlay",
        }
    }

    /// Whether a letter is text here, so that no chord may begin with one.
    #[must_use]
    pub const fn takes_text(self) -> bool {
        matches!(self, Self::Any | Self::Insert | Self::Picker)
    }
}

/// Something a rule can ask about the focused place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fact {
    Arranging,
    ComposerEmpty,
    Gone,
    Offline,
    Searching,
    Sidebar,
    Thread,
    Zoomed,
}

impl Fact {
    const ALL: [Self; 8] = [
        Self::Arranging,
        Self::ComposerEmpty,
        Self::Gone,
        Self::Offline,
        Self::Searching,
        Self::Sidebar,
        Self::Thread,
        Self::Zoomed,
    ];

    const fn name(self) -> &'static str {
        match self {
            Self::Arranging => "arranging",
            Self::ComposerEmpty => "composer-empty",
            Self::Gone => "gone",
            Self::Offline => "offline",
            Self::Searching => "searching",
            Self::Sidebar => "sidebar",
            Self::Thread => "thread",
            Self::Zoomed => "zoomed",
        }
    }

    fn holds(self, state: &Snapshot) -> bool {
        match self {
            Self::Arranging => state.arranging,
            Self::ComposerEmpty => state.composer_empty,
            Self::Gone => state.gone,
            Self::Offline => !state.live,
            Self::Searching => state.searching,
            Self::Sidebar => state.place == Place::Sidebar,
            Self::Thread => state.in_thread,
            Self::Zoomed => state.zoomed,
        }
    }
}

/// Facts that must all be as stated.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Condition(Vec<(Fact, bool)>);

impl Condition {
    fn parse(text: &str) -> Option<Self> {
        text.split("&&")
            .map(|part| {
                let part = part.trim();
                let (name, wanted) = part
                    .strip_prefix('!')
                    .map_or((part, true), |name| (name.trim(), false));
                let fact = Fact::ALL.into_iter().find(|fact| fact.name() == name)?;
                Some((fact, wanted))
            })
            .collect::<Option<_>>()
            .map(Self)
    }

    fn holds(&self, state: &Snapshot) -> bool {
        self.0
            .iter()
            .all(|(fact, wanted)| fact.holds(state) == *wanted)
    }
}

/// A chord and what it does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    pub table: Table,
    pub keys: Vec<Key>,
    rules: Vec<(Condition, Action)>,
    /// The user chose it. Help shows what differs from the preset.
    pub chosen: bool,
}

impl Binding {
    #[must_use]
    pub fn action(&self, state: &Snapshot) -> Option<Action> {
        self.rules
            .iter()
            .find_map(|(condition, action)| condition.holds(state).then_some(*action))
    }

    fn is_begun_by(&self, typed: &[Key]) -> bool {
        self.keys.len() > typed.len() && self.keys.starts_with(typed)
    }
}

/// What the keys typed so far mean.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolved {
    Run(Action),
    /// They begin a longer chord.
    More,
    Nothing,
}

/// The mode a client starts in. A keymap that does everything by chord
/// starts writing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Start {
    #[default]
    Normal,
    Insert,
}

/// The live bindings.
#[derive(Debug, Clone)]
pub struct Keymap {
    bindings: Vec<Binding>,
    pub start: Start,
}

/// One mistake in a keymap, by the setting that holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeymapError {
    pub setting: String,
    pub problem: Problem,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    Unreadable(String),
    UnknownTable,
    UnknownKey,
    UnknownAction(Option<&'static str>),
    UnknownCondition,
    /// The chord begins with a character that is typed there.
    IsText,
    /// Escape always goes back one level.
    Reserved,
    /// One of the two could never be typed.
    Clash(String),
}

impl fmt::Display for KeymapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: ", self.setting)?;
        match &self.problem {
            Problem::Unreadable(why) => f.write_str(why),
            Problem::UnknownTable => {
                let names = Table::ALL.map(Table::name).join(", ");
                write!(f, "no such table. Expected one of: {names}")
            }
            Problem::UnknownKey => {
                f.write_str("no such key. Write it like ctrl-w v, shift-tab or space")
            }
            Problem::UnknownAction(Some(nearest)) => {
                write!(f, "no such action. Did you mean {nearest}?")
            }
            Problem::UnknownAction(None) => f.write_str("no such action"),
            Problem::UnknownCondition => {
                let names = Fact::ALL.map(Fact::name).join(", ");
                write!(f, "no such condition. Expected: {names}")
            }
            Problem::IsText => f.write_str("a chord here must begin with ctrl, alt or a named key"),
            Problem::Reserved => f.write_str("esc always goes back one level"),
            Problem::Clash(other) => write!(f, "it cannot be told from {other}"),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PresetFile {
    #[serde(default)]
    start: Start,
    keys: KeyTables,
}

const DEFAULT_KEYMAP: &str = include_str!("../../keymaps/default.toml");

/// What a preset changes in the default keys.
const fn differences(preset: KeymapPreset) -> Option<&'static str> {
    match preset {
        KeymapPreset::Default => None,
        KeymapPreset::Vim => Some(include_str!("../../keymaps/vim.toml")),
        KeymapPreset::Emacs => Some(include_str!("../../keymaps/emacs.toml")),
        KeymapPreset::Tmux => Some(include_str!("../../keymaps/tmux.toml")),
    }
}

impl Keymap {
    /// `preset` with the user's `keys` over it, and every mistake found.
    #[must_use]
    pub fn load(preset: KeymapPreset, keys: &KeyTables) -> (Self, Vec<KeymapError>) {
        let mut errors = Vec::new();
        let mut keymap = Self {
            bindings: Vec::new(),
            start: Start::default(),
        };
        for text in std::iter::once(DEFAULT_KEYMAP).chain(differences(preset)) {
            match toml::from_str::<PresetFile>(text) {
                Ok(file) => {
                    keymap.start = file.start;
                    keymap.add(&file.keys, false, &mut errors);
                }
                Err(error) => errors.push(KeymapError {
                    setting: "tui.keymap".into(),
                    problem: Problem::Unreadable(error.message().to_owned()),
                }),
            }
        }
        keymap.add(keys, true, &mut errors);
        (keymap, errors)
    }

    fn add(&mut self, tables: &KeyTables, chosen: bool, errors: &mut Vec<KeymapError>) {
        for (name, bindings) in tables {
            let Some(table) = Table::ALL.into_iter().find(|table| table.name() == name) else {
                errors.push(KeymapError {
                    setting: format!("tui.keys.{name}"),
                    problem: Problem::UnknownTable,
                });
                continue;
            };
            for (chord, rules) in bindings {
                if let Err(problem) = self.bind(table, chord, rules, chosen) {
                    errors.push(KeymapError {
                        setting: format!("tui.keys.{name}.\"{chord}\""),
                        problem,
                    });
                }
            }
        }
    }

    /// Give `chord` of `table` another meaning, or none.
    ///
    /// # Errors
    /// It cannot be read, or cannot be told from another. Nothing changes.
    pub fn bind(
        &mut self,
        table: Table,
        chord: &str,
        rules: &KeyRules,
        chosen: bool,
    ) -> Result<(), Problem> {
        let keys = Key::parse_chord(chord).ok_or(Problem::UnknownKey)?;
        if keys.contains(&Key::ESC) {
            return Err(Problem::Reserved);
        }
        if table.takes_text() && keys[0].text().is_some() {
            return Err(Problem::IsText);
        }
        let rules = read_rules(rules)?;
        if rules.is_empty() {
            self.bindings
                .retain(|binding| binding.table != table || binding.keys != keys);
            return Ok(());
        }
        if let Some(other) = self.bindings.iter().find(|binding| {
            binding.table == table
                && (binding.is_begun_by(&keys)
                    || (keys.len() > binding.keys.len() && keys.starts_with(&binding.keys)))
        }) {
            return Err(Problem::Clash(chord_label(&other.keys)));
        }
        self.bindings
            .retain(|binding| binding.table != table || binding.keys != keys);
        self.bindings.push(Binding {
            table,
            keys,
            rules,
            chosen,
        });
        Ok(())
    }

    /// What `typed` means in `table`. A key the table has hides the same key
    /// of [`Table::Any`]; a chord begun in either goes on.
    #[must_use]
    pub fn resolve(&self, table: Table, typed: &[Key], state: &Snapshot) -> Resolved {
        for table in with_any(table) {
            let mut begun = false;
            for binding in self
                .bindings
                .iter()
                .filter(|binding| binding.table == table)
            {
                if binding.keys == typed {
                    if let Some(action) = binding.action(state) {
                        return Resolved::Run(action);
                    }
                }
                begun |= binding.is_begun_by(typed);
            }
            if begun {
                return Resolved::More;
            }
        }
        Resolved::Nothing
    }

    /// The bindings that go on from `typed`, without the ones another hides
    /// or this terminal cannot send.
    pub fn after<'a>(
        &'a self,
        table: Table,
        typed: &'a [Key],
        state: &'a Snapshot,
    ) -> impl Iterator<Item = (&'a Binding, Action)> {
        self.bindings.iter().filter_map(move |binding| {
            let reachable = with_any(table).any(|table| table == binding.table)
                && binding.is_begun_by(typed)
                && (state.enhanced_keyboard
                    || !binding.keys.iter().any(|key| key.needs_enhanced_keyboard()));
            let action = binding.action(state).filter(|_| reachable)?;
            let live = self.resolve(table, &binding.keys, state) == Resolved::Run(action);
            live.then_some((binding, action))
        })
    }

    /// Configured bindings, including rules whose conditions are not currently true.
    pub fn bindings_for(&self, table: Table, action: Action) -> impl Iterator<Item = &Binding> {
        self.bindings.iter().filter(move |binding| {
            binding.table == table && binding.rules.iter().any(|(_, bound)| *bound == action)
        })
    }

    /// An assignment must not hide another action or a prefix in an overlapping scope.
    #[must_use]
    pub fn conflict(&self, table: Table, keys: &[Key], action: Action) -> Option<(Table, Action)> {
        self.bindings.iter().find_map(|binding| {
            let overlaps =
                binding.table == table || binding.table == Table::Any || table == Table::Any;
            let prefix = binding.keys.starts_with(keys) || keys.starts_with(&binding.keys);
            if !overlaps || !prefix {
                return None;
            }
            binding.rules.iter().find_map(|(_, bound)| {
                (*bound != action || binding.keys != keys).then_some((binding.table, *bound))
            })
        })
    }

    /// The shortest live chord that runs `action` in `table`.
    #[must_use]
    pub fn chord_for<'a>(
        &'a self,
        table: Table,
        action: Action,
        state: &'a Snapshot,
    ) -> Option<&'a Binding> {
        self.after(table, &[], state)
            .filter_map(|(binding, bound)| (bound == action).then_some(binding))
            .min_by_key(|binding| binding.keys.len())
    }
}

fn with_any(table: Table) -> impl Iterator<Item = Table> {
    std::iter::once(table).chain((table != Table::Any).then_some(Table::Any))
}

/// The rules of one chord; none when it is unbound.
fn read_rules(rules: &KeyRules) -> Result<Vec<(Condition, Action)>, Problem> {
    match rules {
        KeyRules::Always(action) if action == "none" => Ok(Vec::new()),
        KeyRules::Always(action) => Ok(vec![(Condition::default(), read_action(action)?)]),
        KeyRules::When(rules) => rules
            .iter()
            .map(|rule| {
                let condition = match &rule.when {
                    Some(when) => Condition::parse(when).ok_or(Problem::UnknownCondition)?,
                    None => Condition::default(),
                };
                Ok((condition, read_action(&rule.action)?))
            })
            .collect(),
    }
}

fn read_action(name: &str) -> Result<Action, Problem> {
    Action::from_name(name).ok_or_else(|| {
        let nearest = Action::ALL
            .iter()
            .map(|action| (distance(action.name(), name), action.name()))
            .min()
            .filter(|(distance, _)| *distance <= 3)
            .map(|(_, name)| name);
        Problem::UnknownAction(nearest)
    })
}

/// How many characters must be added, removed or changed to go from one to
/// the other.
fn distance(from: &str, to: &str) -> usize {
    let mut row: Vec<usize> = (0..=to.chars().count()).collect();
    for (above, a) in from.chars().enumerate() {
        let mut diagonal = above;
        row[0] = above + 1;
        for (left, b) in to.chars().enumerate() {
            let changed = diagonal + usize::from(a != b);
            diagonal = row[left + 1];
            row[left + 1] = changed.min(diagonal + 1).min(row[left] + 1);
        }
    }
    row.last().copied().unwrap_or_default()
}

#[cfg(test)]
#[path = "keymap_tests.rs"]
mod tests;
