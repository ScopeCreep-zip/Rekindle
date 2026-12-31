//! One key press, in the one form a keymap and a terminal agree on.

use std::fmt;
use std::str::FromStr;

use terminput::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

/// The modifiers a binding can name, in the order they are written. Hyper
/// and Meta do not survive the terminal library, so none may be bound.
const MODIFIERS: [(&str, KeyModifiers); 4] = [
    ("super", KeyModifiers::SUPER),
    ("ctrl", KeyModifiers::CTRL),
    ("alt", KeyModifiers::ALT),
    ("shift", KeyModifiers::SHIFT),
];

/// Why a written key was refused, in words a keymap's author can act on.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KeyError {
    #[error(
        "a key is modifiers then a key, joined by `-`: `ctrl-shift-h`, `alt-enter`, `space`, `G`"
    )]
    Empty,
    #[error(
        "`{0}` is not a key; a key is one character, f1 to f12, or one of space, enter, esc, tab, backspace, delete, up, down, left, right, home, end, pageup, pagedown, after any of super-, ctrl-, alt-, shift-"
    )]
    Name(String),
    #[error("`{0}` names shift twice: write the small letter with `shift-`, or the capital alone")]
    ShiftTwice(String),
}

/// `letter` in the other case, when that is one character.
fn recased(letter: char, capital: bool) -> Option<char> {
    let mut cased: Box<dyn Iterator<Item = char>> = if capital {
        Box::new(letter.to_uppercase())
    } else {
        Box::new(letter.to_lowercase())
    };
    match (cased.next(), cased.next()) {
        (Some(one), None) => Some(one),
        _ => None,
    }
}

/// The keys with a name of their own.
const KEY_NAMES: [(&str, KeyCode); 14] = [
    ("space", KeyCode::Char(' ')),
    ("enter", KeyCode::Enter),
    ("esc", KeyCode::Esc),
    ("tab", KeyCode::Tab),
    ("backspace", KeyCode::Backspace),
    ("delete", KeyCode::Delete),
    ("up", KeyCode::Up),
    ("down", KeyCode::Down),
    ("left", KeyCode::Left),
    ("right", KeyCode::Right),
    ("home", KeyCode::Home),
    ("end", KeyCode::End),
    ("pageup", KeyCode::PageUp),
    ("pagedown", KeyCode::PageDown),
];

/// A key and the modifiers held with it. Terminals report the same press in
/// several ways, so every value is in one form:
///
/// - a letter typed with Shift alone is the capital, without Shift;
/// - with Ctrl, Alt or Super it is the small letter, and Shift is named;
/// - any other character already says that Shift was held.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key {
    code: KeyCode,
    modifiers: KeyModifiers,
}

impl Key {
    pub const ESC: Self = Self::plain(KeyCode::Esc);
    pub const BACKSPACE: Self = Self::plain(KeyCode::Backspace);

    const fn plain(code: KeyCode) -> Self {
        Self {
            code,
            modifiers: KeyModifiers::NONE,
        }
    }

    fn new(code: KeyCode, held: KeyModifiers) -> Self {
        let mut modifiers = held
            & (KeyModifiers::SUPER | KeyModifiers::CTRL | KeyModifiers::ALT | KeyModifiers::SHIFT);
        // A letter of any script that has one small and one capital form.
        // The terminal library reports back-tab as Tab with Shift already.
        let cased = |typed: char| {
            let (small, capital) = (recased(typed, false)?, recased(typed, true)?);
            (small != capital).then_some((small, capital))
        };
        let code = match code {
            KeyCode::Char(typed) if cased(typed).is_some() => {
                let (small, capital) = cased(typed).unwrap_or((typed, typed));
                let shifted = typed == capital || modifiers.contains(KeyModifiers::SHIFT);
                if (modifiers - KeyModifiers::SHIFT).is_empty() {
                    modifiers = KeyModifiers::NONE;
                    KeyCode::Char(if shifted { capital } else { small })
                } else {
                    modifiers.set(KeyModifiers::SHIFT, shifted);
                    KeyCode::Char(small)
                }
            }
            KeyCode::Char(typed) if typed != ' ' => {
                modifiers.remove(KeyModifiers::SHIFT);
                KeyCode::Char(typed)
            }
            code => code,
        };
        Self { code, modifiers }
    }

    /// The press a terminal reports for it.
    #[cfg(test)]
    pub const fn parts(self) -> (KeyCode, KeyModifiers) {
        (self.code, self.modifiers)
    }

    /// The character this key types, when it types one.
    #[must_use]
    pub fn text(self) -> Option<char> {
        match self.code {
            KeyCode::Char(typed) if (self.modifiers - KeyModifiers::SHIFT).is_empty() => {
                Some(typed)
            }
            _ => None,
        }
    }

    /// Whether this key needs a terminal that tells `Ctrl+Shift+H` from
    /// `Ctrl+H`.
    #[must_use]
    pub fn needs_enhanced_keyboard(self) -> bool {
        matches!(self.code, KeyCode::Char(_))
            && self
                .modifiers
                .contains(KeyModifiers::CTRL | KeyModifiers::SHIFT)
    }

    /// The digit this key is, when it is one typed bare: part of a count.
    #[must_use]
    pub fn digit(self) -> Option<u32> {
        match self.code {
            KeyCode::Char(typed) if self.modifiers.is_empty() => typed.to_digit(10),
            _ => None,
        }
    }

    /// The digit on this key, whatever is held with it: `alt-3` is 3.
    #[must_use]
    pub fn numeral(self) -> Option<u32> {
        match self.code {
            KeyCode::Char(typed) => typed.to_digit(10),
            _ => None,
        }
    }

    /// As a keymap writes it: `ctrl-shift-h`, `space`, `f5`, `G`. Reading
    /// it back gives this key.
    #[must_use]
    pub fn written(self) -> String {
        let mut written = String::new();
        for (name, modifier) in MODIFIERS {
            if self.modifiers.contains(modifier) {
                written.push_str(name);
                written.push('-');
            }
        }
        match self.code {
            KeyCode::F(number) => {
                written.push('f');
                written.push_str(&number.to_string());
            }
            KeyCode::Char(typed) if typed != ' ' => written.push(typed),
            code => {
                let name = KEY_NAMES.iter().find(|(_, named)| *named == code);
                written.push_str(name.map_or("?", |(name, _)| name));
            }
        }
        written
    }

    /// Read `ctrl-shift-h`, `space`, `f5` or `?`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        text.parse().ok()
    }

    /// Read a chord: keys with spaces between them.
    #[must_use]
    pub fn parse_chord(text: &str) -> Option<Vec<Self>> {
        let keys: Vec<Self> = text
            .split_whitespace()
            .map(Self::parse)
            .collect::<Option<_>>()?;
        (!keys.is_empty()).then_some(keys)
    }
}

impl FromStr for Key {
    type Err = KeyError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if text.is_empty() {
            return Err(KeyError::Empty);
        }
        let mut rest = text;
        let mut modifiers = KeyModifiers::NONE;
        while let Some((modifier, after)) = MODIFIERS.iter().find_map(|(name, modifier)| {
            let after = rest.strip_prefix(name)?.strip_prefix('-')?;
            (!after.is_empty()).then_some((*modifier, after))
        }) {
            modifiers |= modifier;
            rest = after;
        }
        let mut characters = rest.chars();
        let code = match (characters.next(), characters.next()) {
            (Some(typed), None) if !typed.is_control() => KeyCode::Char(typed),
            _ => KEY_NAMES
                .iter()
                .find_map(|(name, code)| (*name == rest).then_some(*code))
                .or_else(|| {
                    let number = rest.strip_prefix('f')?.parse().ok()?;
                    (1..=12).contains(&number).then_some(KeyCode::F(number))
                })
                .ok_or_else(|| KeyError::Name(rest.to_owned()))?,
        };
        let capital = matches!(code, KeyCode::Char(typed) if recased(typed, false) != Some(typed));
        if capital && modifiers.contains(KeyModifiers::SHIFT) {
            return Err(KeyError::ShiftTwice(text.to_owned()));
        }
        Ok(Self::new(code, modifiers))
    }
}

/// A key event of the terminal library in the client's vocabulary. A
/// back-tab is Tab with Shift, whether or not the terminal named Shift.
pub fn from_terminal(event: crossterm::event::KeyEvent) -> Option<KeyEvent> {
    let back_tab = event.code == crossterm::event::KeyCode::BackTab;
    let converted = terminput_crossterm::to_terminput(crossterm::event::Event::Key(event)).ok()?;
    let terminput::Event::Key(mut key) = converted else {
        return None;
    };
    if back_tab {
        key.code = KeyCode::Tab;
        key.modifiers |= KeyModifiers::SHIFT;
    }
    Some(key)
}

/// `None` for a key that is none by itself, such as Shift alone, and for one
/// being let go.
pub fn pressed(event: KeyEvent) -> Option<Key> {
    let alone = matches!(
        event.code,
        KeyCode::Modifier(..)
            | KeyCode::CapsLock
            | KeyCode::NumLock
            | KeyCode::ScrollLock
            | KeyCode::PrintScreen
            | KeyCode::Pause
            | KeyCode::Menu
            | KeyCode::KeypadBegin
            | KeyCode::Media(_)
    );
    let let_go = event.kind == KeyEventKind::Release;
    (!alone && !let_go).then(|| Key::new(event.code, event.modifiers))
}

/// As the footer, the menu and help write it: `^W`, `Alt+H`, `Space`.
impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let (KeyCode::Char(typed), KeyModifiers::CTRL) = (self.code, self.modifiers) {
            if typed != ' ' {
                return write!(f, "^{}", typed.to_ascii_uppercase());
            }
        }
        for (name, modifier) in MODIFIERS {
            if self.modifiers.contains(modifier) {
                write!(f, "{}+", capitalised(name))?;
            }
        }
        match self.code {
            KeyCode::F(number) => write!(f, "F{number}"),
            KeyCode::Char(typed) if typed != ' ' && self.modifiers.is_empty() => {
                write!(f, "{typed}")
            }
            KeyCode::Char(typed) if typed != ' ' => write!(f, "{}", typed.to_ascii_uppercase()),
            // As they are printed on the keys.
            KeyCode::PageUp => f.write_str("PgUp"),
            KeyCode::PageDown => f.write_str("PgDn"),
            code => {
                let name = KEY_NAMES.iter().find(|(_, named)| *named == code);
                f.write_str(&capitalised(name.map_or("?", |(name, _)| name)))
            }
        }
    }
}

fn capitalised(name: &str) -> String {
    let mut characters = name.chars();
    characters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(characters).collect()
    })
}

/// A chord as it is shown: `^W V`.
#[must_use]
pub fn chord_label(keys: &[Key]) -> String {
    let labels: Vec<String> = keys.iter().map(Key::to_string).collect();
    labels.join(" ")
}

#[cfg(test)]
#[path = "key_tests.rs"]
mod tests;
