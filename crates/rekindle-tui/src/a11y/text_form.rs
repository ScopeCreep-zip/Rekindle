//! The tree as text, a node a line. A name is always quoted and escaped,
//! so nothing a person wrote can pass for a line, a mark or an action.

use std::fmt::Write as _;

use super::Numbered;

/// `text` between quotes, with everything that could end a line or a
/// quotation written as an escape.
fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            // Line and paragraph separators and next-line end a line in
            // some readers; every other control character is hidden.
            '\u{2028}' | '\u{2029}' | '\u{0085}' => {
                let _ = write!(out, "\\u{:04x}", u32::from(character));
            }
            character if character.is_control() => {
                let _ = write!(out, "\\u{:04x}", u32::from(character));
            }
            character => out.push(character),
        }
    }
    out.push('"');
    out
}

/// One line a node: its number, role and name first, then its value, its
/// place in its set, its marks, and the actions that work on it now.
pub fn text_form(numbered: &[Numbered<'_>]) -> String {
    let mut out = String::new();
    for entry in numbered {
        let node = entry.node;
        let indent = "  ".repeat(entry.depth);
        let _ = write!(
            out,
            "{indent}{} {} {}",
            entry.id.0,
            node.role.name(),
            quoted(&node.name)
        );
        if let Some(value) = &node.value {
            let _ = write!(out, " = {}", quoted(value));
        }
        let (place, of) = entry.of_set;
        if of > 1 {
            let _ = write!(out, " {place}/{of}");
        }
        if node.unread > 0 {
            let _ = write!(out, " unread={}", node.unread);
        }
        for (holds, mark) in [
            (node.focused, "*focused"),
            (node.selected == Some(true), "*selected"),
            (node.relayed, "*relayed"),
        ] {
            if holds {
                let _ = write!(out, " {mark}");
            }
        }
        if !node.actions.is_empty() {
            let _ = write!(out, " act:{}", node.actions.join("|"));
        }
        out.push('\n');
    }
    out
}
