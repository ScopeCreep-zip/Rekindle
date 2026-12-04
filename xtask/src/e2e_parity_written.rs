//! `check-e2e-parity` rule (c): which `data-*` attributes the app *writes*.
//!
//! A selector naming an attribute (`[data-x]`, `closest("[data-x=…]")`, a
//! served CSS rule) is a use, not a definition: counting it let an e2e
//! selector and an app selector vouch for each other while nothing in the app
//! sets the attribute (Kobalte's `data-popper-positioner` passed that way).
//! An attribute is written when the app text holds one of:
//!
//! - a JSX/HTML attribute: `data-x={…}`, `data-x="…"`, or bare `data-x`
//!   followed by the tag's end, a spread or the next attribute;
//! - a quoted object key or getter spread as props: `"data-x": …`,
//!   `["data-x"]: …`, `get "data-x"() { … }`;
//! - `setAttribute("data-x", …)` / `toggleAttribute("data-x", …)`;
//! - a `dataset` assignment: `el.dataset.x = …` (not `==`).
//!
//! A name built from a prefix (`` setAttribute(`data-skin-${k}`, …) ``)
//! counts when that prefix is written the same way.

use std::collections::HashSet;

/// The `data-*` names (and built prefixes ending in `-`) the app writes.
#[derive(Debug, Default)]
pub(crate) struct Written {
    pub(crate) names: HashSet<String>,
    pub(crate) prefixes: HashSet<String>,
}

fn name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_'
}

fn skip_ws(c: &[char], mut i: usize) -> usize {
    while i < c.len() && c[i].is_whitespace() {
        i += 1;
    }
    i
}

/// Text before `i` (exclusive), whitespace trimmed, ends with `word` + `(`.
fn called(c: &[char], i: usize, words: &[&str]) -> bool {
    let mut j = i;
    while j > 0 && c[j - 1].is_whitespace() {
        j -= 1;
    }
    if j == 0 || c[j - 1] != '(' {
        return false;
    }
    let before: String = c[j.saturating_sub(17)..j - 1].iter().collect();
    words.iter().any(|w| before.ends_with(w))
}

/// After a bare JSX attribute: the tag ends, a spread or the next attribute
/// follows. Prose (`data-x on the row`) does not match: `on` is not followed
/// by `=` or `{`.
fn jsx_follow(c: &[char], i: usize) -> bool {
    let j = skip_ws(c, i);
    match c.get(j) {
        Some('>') => true,
        Some('/') => c.get(j + 1) == Some(&'>'),
        Some('{') => c.get(j + 1..j + 4).is_some_and(|s| s == ['.', '.', '.']),
        Some(&ch) if ch.is_ascii_alphabetic() => {
            let mut k = j;
            while k < c.len() && name_char(c[k]) {
                k += 1;
            }
            matches!(c.get(k), Some('=' | '{'))
        }
        _ => false,
    }
}

impl Written {
    pub(crate) fn scan(text: &str) -> Self {
        let mut out = Self::default();
        let c: Vec<char> = text.chars().collect();
        let mut i = 0;
        while i + 5 < c.len() {
            if c[i..i + 5] != ['d', 'a', 't', 'a', '-'] || (i > 0 && name_char(c[i - 1])) {
                i += 1;
                continue;
            }
            let start = i;
            let mut end = i + 5;
            while end < c.len() && name_char(c[end]) {
                end += 1;
            }
            let name: String = c[start..end].iter().collect();
            i = end;
            let prev = if start > 0 { c[start - 1] } else { ' ' };
            let next = c.get(end).copied();
            let built = name.ends_with('-')
                && (next == Some('{') || (next == Some('$') && c.get(end + 1) == Some(&'{')));
            let quoted = matches!(prev, '"' | '\'' | '`');
            let written = if quoted {
                // closing quote of a whole-name string, or the hole of a built one
                let close = if built { true } else { next == Some(prev) };
                let after = skip_ws(&c, end + usize::from(next == Some(prev)));
                let key = match c.get(after) {
                    Some(':') => true,
                    // `["data-x"]: …`, a computed key
                    Some(']') => {
                        start >= 2
                            && c[start - 2] == '['
                            && c.get(skip_ws(&c, after + 1)) == Some(&':')
                    }
                    // `get "data-x"() { … }`, a props getter
                    Some('(') => {
                        let before: String = c[start.saturating_sub(6)..start - 1].iter().collect();
                        before.trim_end().ends_with("get")
                    }
                    _ => false,
                };
                close
                    && (called(&c, start - 1, &["setAttribute", "toggleAttribute"])
                        || (!built && key))
            } else if prev.is_whitespace() {
                match next {
                    Some('=') => c.get(end + 1) != Some(&'='),
                    _ => !built && jsx_follow(&c, end),
                }
            } else {
                false
            };
            if written {
                if built {
                    out.prefixes.insert(name);
                } else {
                    out.names.insert(name);
                }
            }
        }
        // `dataset.camel = …` assignments, kebab-cased.
        let mut j = 0;
        while let Some(off) = text[j..].find("dataset.") {
            let s = j + off + "dataset.".len();
            let camel: String = text[s..]
                .chars()
                .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
                .collect();
            let rest = text[s + camel.len()..].trim_start();
            if !camel.is_empty() && rest.starts_with('=') && !rest.starts_with("==") {
                let mut kebab = String::from("data-");
                for ch in camel.chars() {
                    if ch.is_ascii_uppercase() {
                        kebab.push('-');
                    }
                    kebab.push(ch.to_ascii_lowercase());
                }
                out.names.insert(kebab);
            }
            j = s;
        }
        out
    }

    pub(crate) fn has(&self, name: &str) -> bool {
        self.names.contains(name)
            || self
                .prefixes
                .iter()
                .any(|p| name.len() > p.len() && name.starts_with(p.as_str()))
    }
}

#[cfg(test)]
#[path = "e2e_parity_written_tests.rs"]
mod tests;
