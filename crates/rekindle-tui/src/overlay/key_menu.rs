//! The keys that go on from what was typed. It is a view of the live
//! bindings: an action without a key is not in it, and the groups give only
//! the order.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Widget;

use super::framed;
use crate::input::action::{Action, Group, Snapshot};
use crate::input::key::{chord_label, Key};
use crate::input::keymap::{Keymap, Table};
use crate::input::mode::Chord;
use crate::pane::list::{fit, width};
use crate::tokens::{Theme, Token};
use crate::words::overlay as words;

/// The most cells a label with its reason takes before it is cut.
const LONGEST_LABEL: usize = 44;

/// Actions that differ only in where they go share a row when all of them
/// have a key.
const FAMILIES: &[(&str, &[Action])] = &[
    (
        words::FOCUS,
        &[
            Action::FocusLeft,
            Action::FocusDown,
            Action::FocusUp,
            Action::FocusRight,
        ],
    ),
    (
        words::SWAP,
        &[
            Action::SwapLeft,
            Action::SwapDown,
            Action::SwapUp,
            Action::SwapRight,
        ],
    ),
    (
        words::MOVE_BORDER,
        &[
            Action::ResizeLeft,
            Action::ResizeDown,
            Action::ResizeUp,
            Action::ResizeRight,
        ],
    ),
    (
        words::TO_EDGE,
        &[
            Action::EdgeLeft,
            Action::EdgeDown,
            Action::EdgeUp,
            Action::EdgeRight,
        ],
    ),
];

/// A key, or several, and what they do.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    group: Group,
    keys: String,
    label: String,
    /// Why it cannot run now. It stays listed, with this beside it.
    refused: Option<&'static str>,
}

/// What can be typed next, by group.
fn entries(chord: &Chord, keymap: &Keymap, state: &Snapshot) -> Vec<Entry> {
    let depth = chord.typed.len();
    let mut single: Vec<(Vec<Key>, Action)> = Vec::new();
    let mut deeper: Vec<(Key, Group, usize)> = Vec::new();
    // One action that a run of digit keys runs, each naming its number.
    let mut numbered: Vec<String> = Vec::new();
    // A menu lists its own keys. Those that work anywhere are in help, except
    // where they go on from what was typed.
    let own = |table: Table| depth > 0 || table == chord.table;
    let live = keymap.after(chord.table, &chord.typed, state);
    for (binding, action) in live.filter(|(binding, _)| own(binding.table)) {
        let rest = &binding.keys[depth..];
        let numeral = rest.first().and_then(|key| key.numeral());
        if let ([key], Action::GoToTab, Some(_)) = (rest, action, numeral) {
            numbered.push(chord_label(&[*key]));
        } else if let [key] = rest {
            // Several keys may do one thing; the shortest to read is shown.
            let shorter = |held: &[Key]| width(&chord_label(rest)) < width(&chord_label(held));
            match single.iter_mut().find(|(_, held)| *held == action) {
                None => single.push((vec![*key], action)),
                Some((held, _)) if shorter(held) => *held = vec![*key],
                Some(_) => {}
            }
        } else if let Some((.., count)) = deeper.iter_mut().find(|(key, ..)| *key == rest[0]) {
            *count += 1;
        } else {
            deeper.push((rest[0], action.group(), 1));
        }
    }
    let mut entries = Vec::new();
    for (label, family) in FAMILIES {
        let keys: Vec<String> = family
            .iter()
            .filter_map(|action| single.iter().find(|(_, held)| held == action))
            .map(|(keys, _)| chord_label(keys))
            .collect();
        if keys.len() == family.len() {
            single.retain(|(_, action)| !family.contains(action));
            entries.push(Entry {
                group: family[0].group(),
                keys: joined(&keys),
                label: (*label).to_owned(),
                // Refused only when every one of them is; then the first
                // says why.
                refused: family
                    .iter()
                    .map(|action| action.refusal(state))
                    .collect::<Option<Vec<_>>>()
                    .and_then(|whys| whys.first().copied()),
            });
        }
    }
    if !numbered.is_empty() {
        numbered.sort();
        entries.push(Entry {
            group: Action::GoToTab.group(),
            keys: joined(&numbered),
            label: Action::GoToTab.label().to_owned(),
            refused: None,
        });
    }
    entries.extend(single.into_iter().map(|(keys, action)| Entry {
        group: action.group(),
        keys: chord_label(&keys),
        label: action.label().to_owned(),
        refused: action.refusal(state),
    }));
    entries.extend(deeper.into_iter().map(|(key, group, count)| Entry {
        group,
        keys: key.to_string(),
        label: words::more(&group.label().to_lowercase(), count),
        refused: None,
    }));
    let order = |entry: &Entry| Group::ALL.iter().position(|group| *group == entry.group);
    entries.sort_by_key(order);
    entries
}

/// `h j k l`; `1-9` for a run of digits, and `alt-1-9` for one held with
/// the same keys.
fn joined(keys: &[String]) -> String {
    let split = |key: &String| {
        let digits = key.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        key.split_at_checked(digits)
            .filter(|(_, digit)| !digit.is_empty())
            .map(|(held, digit)| (held.to_owned(), digit.to_owned()))
    };
    let parts: Option<Vec<(String, String)>> = keys.iter().map(split).collect();
    match parts.as_deref() {
        Some([(held, first), .., (_, last)])
            if parts.iter().flatten().all(|(other, _)| other == held) =>
        {
            format!("{held}{first}-{last}")
        }
        _ => keys.join(" "),
    }
}

/// The page of the menu that is shown, and how many there are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pages {
    pub shown: usize,
    pub of: usize,
    /// The cells the menu took.
    pub area: Rect,
}

/// Draw the menu of `chord` over the bottom of `screen`.
pub fn draw(
    chord: &Chord,
    page: usize,
    keymap: &Keymap,
    state: &Snapshot,
    theme: &Theme,
    screen: Rect,
    buffer: &mut Buffer,
) -> Pages {
    let entries = entries(chord, keymap, state);
    let mut lines: Vec<(bool, String, String, bool)> = Vec::new();
    let mut group = None;
    for entry in &entries {
        if group != Some(entry.group) {
            group = Some(entry.group);
            lines.push((
                true,
                String::new(),
                entry.group.label().to_uppercase(),
                false,
            ));
        }
        // What cannot run says why, after its name.
        let label = match entry.refused {
            Some(why) => format!("{}  {why}", entry.label),
            None => entry.label.clone(),
        };
        lines.push((false, entry.keys.clone(), label, entry.refused.is_some()));
    }
    let keys = lines.iter().map(|line| width(&line.1)).max().unwrap_or(0);
    // A reason is cut before it costs the menu a column.
    let widest = lines
        .iter()
        .map(|line| width(&line.2).min(LONGEST_LABEL))
        .max()
        .unwrap_or(0);
    let column = keys + widest + 4;
    let inner = usize::from(screen.width.saturating_sub(2));
    let columns = (inner / column.max(1)).max(1);
    let most = usize::from(screen.height.saturating_sub(4) / 2).max(4);
    let rows = lines.len().div_ceil(columns).clamp(1, most);
    let on_page = rows * columns;
    let of = lines.len().div_ceil(on_page).max(1);
    let shown = page % of;
    let height = u16::try_from(rows + 2)
        .unwrap_or(screen.height)
        .min(screen.height);
    let area = Rect {
        y: screen.bottom() - height,
        height,
        ..screen
    };
    let typed = if chord.typed.is_empty() {
        chord.table.name().to_owned()
    } else {
        chord_label(&chord.typed)
    };
    let note = if of > 1 {
        words::page(shown + 1, of)
    } else {
        String::new()
    };
    let inside = framed(&typed, &note, theme, area, buffer);
    let cells = usize::from(inside.width) / columns;
    for (at, (heading, key, label, refused)) in
        lines.iter().skip(shown * on_page).take(on_page).enumerate()
    {
        let (Ok(x), Ok(y)) = (u16::try_from(at / rows * cells), u16::try_from(at % rows)) else {
            continue;
        };
        let place = Rect {
            x: inside.x + x,
            y: inside.y + y,
            width: u16::try_from(cells).unwrap_or(inside.width),
            height: 1,
        };
        // A section's name is quiet lettering. A key that works is in the
        // accent with its label in the body's tone; one that would be
        // refused stays listed, receded.
        let line = if *heading {
            Line::styled(fit(label, cells, theme), theme.text(Token::Faint))
        } else {
            let pad = " ".repeat(keys.saturating_sub(width(key)) + 2);
            let label = fit(label, cells.saturating_sub(keys + 2), theme);
            let (key_style, label_style) = if *refused {
                (theme.text(Token::Faint), theme.text(Token::Faint))
            } else {
                (theme.text(Token::Accent), theme.text(Token::Body))
            };
            Line::from(vec![
                Span::styled(format!("{key}{pad}"), key_style),
                Span::styled(label, label_style),
            ])
        };
        line.render(place, buffer);
    }
    Pages { shown, of, area }
}

#[cfg(test)]
#[path = "key_menu_tests.rs"]
mod tests;
