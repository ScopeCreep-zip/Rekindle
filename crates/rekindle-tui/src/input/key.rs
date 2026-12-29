//! One key press, in the one form a keymap and a terminal agree on.

use std::fmt;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// The modifiers a binding can name, in the order they are written.
const MODIFIERS: [(&str, KeyModifiers); 4] = [
    ("super", KeyModifiers::SUPER),
    ("ctrl", KeyModifiers::CONTROL),
    ("alt", KeyModifiers::ALT),
    ("shift", KeyModifiers::SHIFT),
];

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
            & (KeyModifiers::SUPER
                | KeyModifiers::CONTROL
                | KeyModifiers::ALT
                | KeyModifiers::SHIFT);
        let code = match code {
            KeyCode::BackTab => {
                modifiers |= KeyModifiers::SHIFT;
                KeyCode::Tab
            }
            KeyCode::Char(typed) if typed.is_ascii_alphabetic() => {
                let capital = typed.is_ascii_uppercase() || modifiers.contains(KeyModifiers::SHIFT);
                if (modifiers - KeyModifiers::SHIFT).is_empty() {
                    modifiers = KeyModifiers::NONE;
                    KeyCode::Char(if capital {
                        typed.to_ascii_uppercase()
                    } else {
                        typed
                    })
                } else {
                    modifiers.set(KeyModifiers::SHIFT, capital);
                    KeyCode::Char(typed.to_ascii_lowercase())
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
                .contains(KeyModifiers::CONTROL | KeyModifiers::SHIFT)
    }

    /// Read `ctrl-shift-h`, `space`, `f5` or `?`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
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
            (Some(typed), None) => KeyCode::Char(typed),
            _ => KEY_NAMES
                .iter()
                .find_map(|(name, code)| (*name == rest).then_some(*code))
                .or_else(|| {
                    let number = rest.strip_prefix('f')?.parse().ok()?;
                    (1..=12).contains(&number).then_some(KeyCode::F(number))
                })?,
        };
        Some(Self::new(code, modifiers))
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

/// `None` for a key that is none by itself, such as Shift alone, and for one
/// being let go.
pub fn pressed(event: KeyEvent) -> Option<Key> {
    let alone = matches!(
        event.code,
        KeyCode::Modifier(_)
            | KeyCode::CapsLock
            | KeyCode::NumLock
            | KeyCode::ScrollLock
            | KeyCode::Null
    );
    (!alone && !event.is_release()).then(|| Key::new(event.code, event.modifiers))
}

/// As the footer, the menu and help write it: `^W`, `Alt+H`, `Space`.
impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let (KeyCode::Char(typed), KeyModifiers::CONTROL) = (self.code, self.modifiers) {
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
