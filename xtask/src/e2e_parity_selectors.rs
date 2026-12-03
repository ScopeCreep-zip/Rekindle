//! `check-e2e-parity` rule (c), dead selectors: a class, `data-*`
//! attribute or `data-testid` value an e2e selector names must exist in the
//! app: somewhere under `src/` or in the Host's tree and served-CSS
//! generators ([`crate::e2e_parity::SELECTOR_SOURCES`]). A renamed class
//! otherwise leaves a spec that waits on nothing, or (worse, under
//! `.filter`) passes on nothing.
//!
//! Selectors are taken conservatively, as literals only: the first argument
//! of `$`, `$$`, `querySelector`, `querySelectorAll`, `closest` and
//! `matches`, and the second of the walk's `shown`, `gone`, `present` and
//! `byText`, written inline or as a `const` of the same file; and any
//! string holding an attribute selector (`[data-…`). A class written next
//! to a template hole (`.skin-${kind}`) is partial and skipped. A class
//! the app builds from a prefix (`` `skin-node-${kind}` ``,
//! `format!("skin-node-{kind}")`) exists when that prefix does.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use crate::e2e_parity::E2eFile;
use crate::e2e_parity_lex::{Token, HOLE};

/// Names e2e selects that the app does not write itself, each with why.
/// Keys are `class:<name>`, `attr:<data-name>` or `testid:<value>`; an
/// entry the app now defines, or no e2e selector names, fails as stale.
pub(crate) const ALLOW: &[(&str, &str)] = &[(
    "attr:data-popper-positioner",
    "Kobalte's Popper sets it on the wrapper of every positioned menu and popover \
     (@kobalte/core, a dependency): the app renders those menus but never writes the attribute",
)];

const FIRST_ARG: [&str; 6] = [
    "$",
    "$$",
    "querySelector",
    "querySelectorAll",
    "closest",
    "matches",
];
const SECOND_ARG: [&str; 4] = ["shown", "gone", "present", "byText"];

/// What one selector names.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Names {
    pub(crate) classes: BTreeSet<String>,
    pub(crate) attrs: BTreeSet<String>,
    pub(crate) testids: BTreeSet<String>,
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_'
}

/// The classes, `data-*` attribute names and `data-testid` values `sel` names.
pub(crate) fn parse(sel: &str, out: &mut Names) {
    let text = sel.replace("\\\"", "\"").replace("\\'", "'");
    if text.starts_with("//")
        || text.starts_with("aria/")
        || text.starts_with('=')
        || text.starts_with("*=")
    {
        return;
    }
    let chars: Vec<char> = text.chars().collect();
    let run_end = |from: usize| {
        let mut end = from;
        while end < chars.len() && ident_char(chars[end]) {
            end += 1;
        }
        end
    };
    let mut at = 0;
    while at < chars.len() {
        match chars[at] {
            quote @ ('"' | '\'') => {
                at += 1;
                while at < chars.len() && chars[at] != quote {
                    at += 1;
                }
                at += 1;
            }
            '[' => {
                let name_end = run_end(at + 1);
                let name: String = chars[at + 1..name_end].iter().collect();
                let mut op_end = name_end;
                while op_end < chars.len() && "^$*~|=".contains(chars[op_end]) {
                    op_end += 1;
                }
                let value: String = match chars.get(op_end) {
                    Some(&quote @ ('"' | '\'')) => chars[op_end + 1..]
                        .iter()
                        .take_while(|ch| **ch != quote)
                        .collect(),
                    _ => String::new(),
                };
                let partial = chars.get(op_end) == Some(&HOLE);
                if name.starts_with("data-") && !partial {
                    out.attrs.insert(name.clone());
                }
                if name == "data-testid" && !value.is_empty() && !value.contains(HOLE) {
                    out.testids.insert(value);
                }
                while at < chars.len() && chars[at] != ']' {
                    at += 1;
                }
                at += 1;
            }
            '.' if chars
                .get(at + 1)
                .is_some_and(|n| n.is_ascii_alphabetic() || *n == '_' || *n == '-')
                && !(at > 0 && chars[at - 1].is_ascii_alphanumeric()) =>
            {
                let end = run_end(at + 1);
                let partial = chars.get(end) == Some(&HOLE) || (at > 0 && chars[at - 1] == HOLE);
                if !partial {
                    out.classes.insert(chars[at + 1..end].iter().collect());
                }
                at = end;
            }
            _ => at += 1,
        }
    }
}

/// `const NAME = "literal"` bindings of one file.
fn consts(toks: &[Token]) -> BTreeMap<&str, &str> {
    toks.windows(4)
        .filter_map(|w| {
            let decl = matches!(w[0].ident(), Some("const" | "let"));
            match (decl, w[1].ident(), w[2].is('='), w[3].str()) {
                (true, Some(name), true, Some(v)) => Some((name, v)),
                _ => None,
            }
        })
        .collect()
}

/// Every selector literal of one file, with its line.
pub(crate) fn selectors(toks: &[Token]) -> Vec<(usize, String)> {
    let bound = consts(toks);
    let arg = |t: Option<&Token>| -> Option<String> {
        let t = t?;
        t.str().map(str::to_owned).or_else(|| {
            t.ident()
                .and_then(|n| bound.get(n))
                .map(|v| (*v).to_owned())
        })
    };
    let mut out = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        if let Some(s) = t.str() {
            if s.contains("[data-") {
                out.push((t.line, s.to_owned()));
                continue;
            }
        }
        let Some(name) = t.ident() else { continue };
        if !toks.get(i + 1).is_some_and(|n| n.is('(')) {
            continue;
        }
        let found = if FIRST_ARG.contains(&name) {
            arg(toks.get(i + 2))
        } else if SECOND_ARG.contains(&name) && toks.get(i + 3).is_some_and(|n| n.is(',')) {
            arg(toks.get(i + 4))
        } else {
            None
        };
        if let Some(sel) = found {
            out.push((t.line, sel));
        }
    }
    out
}

/// What the app's text defines: its identifier-like runs, the prefixes it
/// builds names from, and the `dataset.<name>` properties it sets.
pub(crate) struct Corpus {
    words: HashSet<String>,
    prefixes: HashSet<String>,
    dataset: HashSet<String>,
}

impl Corpus {
    pub(crate) fn new(text: &str) -> Self {
        let mut words = HashSet::new();
        let mut prefixes = HashSet::new();
        let mut dataset = HashSet::new();
        let c: Vec<char> = text.chars().collect();
        let mut i = 0;
        while i < c.len() {
            if !ident_char(c[i]) {
                i += 1;
                continue;
            }
            let start = i;
            while i < c.len() && ident_char(c[i]) {
                i += 1;
            }
            let word: String = c[start..i].iter().collect();
            let next = c.get(i).copied();
            let builds = word.ends_with('-')
                && (next == Some('{') || (next == Some('$') && c.get(i + 1) == Some(&'{')));
            if builds {
                prefixes.insert(word.clone());
            }
            if start >= 8 && c[start - 8..start].iter().collect::<String>() == "dataset." {
                dataset.insert(word.clone());
            }
            words.insert(word);
        }
        Self {
            words,
            prefixes,
            dataset,
        }
    }

    fn built(&self, name: &str) -> bool {
        self.prefixes
            .iter()
            .any(|p| name.len() > p.len() && name.starts_with(p.as_str()))
    }

    fn has_class(&self, name: &str) -> bool {
        self.words.contains(name) || self.built(name)
    }

    fn has_attr(&self, name: &str) -> bool {
        let camel: String = {
            let mut out = String::new();
            let mut up = false;
            for ch in name.trim_start_matches("data-").chars() {
                if ch == '-' {
                    up = true;
                } else if up {
                    out.push(ch.to_ascii_uppercase());
                    up = false;
                } else {
                    out.push(ch);
                }
            }
            out
        };
        self.words.contains(name) || self.dataset.contains(&camel) || self.built(name)
    }
}

/// The `data-*` attributes the suite marks elements with itself
/// (`setAttribute("data-x", …)`, `el.dataset.x = …`): selecting them later
/// is the spec's own bookkeeping, not an app name.
pub(crate) fn e2e_markers(files: &[E2eFile]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for f in files {
        for (i, w) in f.toks.windows(3).enumerate() {
            if matches!(w[0].ident(), Some("setAttribute" | "toggleAttribute")) && w[1].is('(') {
                if let Some(name) = w[2].str() {
                    out.insert(name.to_owned());
                }
            }
            let assigned = f.toks.get(i + 3).is_some_and(|t| t.is('='))
                && !f.toks.get(i + 4).is_some_and(|t| t.is('='));
            if w[0].ident() == Some("dataset") && w[1].is('.') && assigned {
                if let Some(camel) = w[2].ident() {
                    let mut kebab = String::from("data-");
                    for ch in camel.chars() {
                        if ch.is_ascii_uppercase() {
                            kebab.push('-');
                        }
                        kebab.push(ch.to_ascii_lowercase());
                    }
                    out.insert(kebab);
                }
            }
        }
    }
    out
}

/// Rule (c) hits over `files` against the app text `corpus`.
pub(crate) fn dead(files: &[E2eFile], corpus: &str) -> Vec<String> {
    dead_with(files, &Corpus::new(corpus), ALLOW)
}

pub(crate) fn dead_with(files: &[E2eFile], app: &Corpus, allow: &[(&str, &str)]) -> Vec<String> {
    let mut hits = Vec::new();
    let marked = e2e_markers(files);
    let mut used: BTreeSet<String> = BTreeSet::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for f in files {
        for (line, sel) in selectors(&f.toks) {
            let mut n = Names::default();
            parse(&sel, &mut n);
            let keyed = n
                .classes
                .iter()
                .map(|c| (format!("class:{c}"), app.has_class(c)))
                .chain(
                    n.attrs
                        .iter()
                        .map(|a| (format!("attr:{a}"), app.has_attr(a) || marked.contains(a))),
                )
                .chain(
                    n.testids
                        .iter()
                        .map(|t| (format!("testid:{t}"), app.words.contains(t))),
                );
            for (key, exists) in keyed {
                used.insert(key.clone());
                if exists || allow.iter().any(|(k, _)| *k == key) {
                    continue;
                }
                if seen.insert(format!("{}:{key}", f.rel)) {
                    hits.push(format!(
                        "{}:{line}  `{key}` (in `{}`) exists nowhere in src/ or the Host's \
                         generators: the app renamed or removed it",
                        f.rel,
                        sel.replace(HOLE, "${…}")
                    ));
                }
            }
        }
    }
    for (key, reason) in allow {
        if reason.trim().is_empty() {
            hits.push(format!("ALLOW `{key}` gives no reason"));
        }
        let defined = match key.split_once(':') {
            Some(("class", c)) => app.has_class(c),
            Some(("attr", a)) => app.has_attr(a),
            Some(("testid", t)) => app.words.contains(t),
            _ => false,
        };
        if defined {
            hits.push(format!(
                "ALLOW `{key}`: the app defines it now; remove the entry"
            ));
        }
        if !used.contains(*key) {
            hits.push(format!(
                "ALLOW `{key}`: no e2e selector names it any more; remove it"
            ));
        }
    }
    hits
}

#[cfg(test)]
#[path = "e2e_parity_selectors_tests.rs"]
mod tests;
