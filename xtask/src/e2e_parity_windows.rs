//! `check-e2e-parity` rule (b), window kinds: every window the app can
//! open is reached by the real-app suite, or is in [`EXEMPT`] with the
//! reason no spec can reach it yet. The app's window inventory is read
//! from its own registries:
//!
//! - the native labels: `src-tauri/src/window_labels.rs`
//!   (`WindowKind::pattern`, a singleton label or a `prefix-*` pattern);
//! - the document kinds: `src/utils/window_kind.ts` (`WindowKind`, what
//!   `<html data-window>` names, finer than the labels: `group-chat`,
//!   `community-browser`);
//! - the routes: `src/main.tsx` (`route() === "/x"`,
//!   `route().startsWith("/x")`).
//!
//! A label is reached when an e2e string (not an object key) is that label (`"settings"`) or
//! starts with its prefix (`` `chat-${id}` ``); a document kind when an e2e
//! string is the kind, names `data-window="kind"` or starts with `kind-`;
//! a route when the label or kind of the same name is reached. A route
//! with no label or kind of its name fails outright: the suite could not
//! name the window it renders.

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::{anyhow, Context, Result};

use crate::e2e_parity::E2eFile;
use crate::e2e_parity_lex::{tokens, Token};

pub(crate) const LABELS: &str = "src-tauri/src/window_labels.rs";
pub(crate) const KINDS: &str = "src/utils/window_kind.ts";
pub(crate) const ROUTER: &str = "src/main.tsx";

/// Windows no e2e file reaches, each with why (reviewed: a new entry needs
/// a reason a reviewer accepts, and an entry whose window is reached, or no
/// longer exists, fails as stale). Keys are `label:<pattern>`,
/// `kind:<data-window>` or `route:<path>`.
pub(crate) const EXEMPT: &[(&str, &str)] = &[(
    "kind:community-browser",
    "No control opens it: every frontend call of `openCommunityWindow` passes a community \
     (CommunityListCompact, LocalSearchPanel, Infoview, shell_runners), and only \
     `open_community_window` with no id opens the browser (src-tauri/src/windows/mod.rs). \
     A spec reaches it with the control that opens it.",
)];

/// The app's window inventory.
#[derive(Debug, Default)]
pub(crate) struct Inventory {
    /// `WindowKind::pattern` values: `login`, `chat-*`, …
    pub(crate) labels: Vec<String>,
    /// `WindowKind` (TS) members: `chat`, `group-chat`, …
    pub(crate) kinds: Vec<String>,
    /// Router paths: `/login`, `/chat`, `/popup/`, …
    pub(crate) routes: Vec<String>,
}

/// `pub const NAME: &str = "value";` lines of `src`.
fn str_consts(src: &str) -> Vec<(String, String)> {
    src.lines()
        .filter_map(|l| {
            let rest = l.trim().strip_prefix("pub const ")?;
            let (name, rest) = rest.split_once(": &str = \"")?;
            let value = rest.strip_suffix("\";")?;
            Some((name.to_owned(), value.to_owned()))
        })
        .collect()
}

/// The patterns `WindowKind::pattern` answers, consts resolved.
pub(crate) fn label_patterns(src: &str) -> Result<Vec<String>> {
    let consts = str_consts(src);
    let start = src
        .find("fn pattern(")
        .ok_or_else(|| anyhow!("{LABELS}: no `fn pattern(`"))?;
    let body = &src[start..];
    let end = body
        .find("\n    }\n")
        .ok_or_else(|| anyhow!("{LABELS}: `fn pattern` has no end"))?;
    let mut out = Vec::new();
    for arm in body[..end].lines().filter_map(|l| l.split_once("=>")) {
        let value = arm.1.trim().trim_end_matches(',');
        let pattern = if let Some(lit) = value.strip_prefix('"') {
            lit.trim_end_matches('"').to_owned()
        } else {
            consts
                .iter()
                .find(|(n, _)| n == value)
                .map(|(_, v)| v.clone())
                .ok_or_else(|| anyhow!("{LABELS}: `{value}` is no `&str` const"))?
        };
        out.push(pattern);
    }
    if out.is_empty() {
        return Err(anyhow!("{LABELS}: `fn pattern` names no label"));
    }
    Ok(out)
}

/// The members of `export type WindowKind = | "a" | "b";`.
pub(crate) fn document_kinds(src: &str) -> Result<Vec<String>> {
    let toks = tokens(src);
    let at = toks
        .windows(2)
        .position(|w| w[0].ident() == Some("type") && w[1].ident() == Some("WindowKind"))
        .ok_or_else(|| anyhow!("{KINDS}: no `type WindowKind`"))?;
    let out: Vec<String> = toks[at..]
        .iter()
        .take_while(|t| !t.is(';'))
        .filter_map(Token::str)
        .map(str::to_owned)
        .collect();
    if out.is_empty() {
        return Err(anyhow!("{KINDS}: `WindowKind` has no member"));
    }
    Ok(out)
}

/// The paths the router matches (`route() === "/x"`, `route().startsWith("/x")`).
pub(crate) fn routes(src: &str) -> Vec<String> {
    let toks = tokens(src);
    let mut out = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        if t.ident() != Some("route") {
            continue;
        }
        let rest = &toks[i + 1..];
        let lit = rest
            .iter()
            .take(8)
            .find_map(Token::str)
            .filter(|s| s.starts_with('/'));
        let call = rest.len() > 2 && rest[0].is('(') && rest[1].is(')');
        if let (true, Some(path)) = (call, lit) {
            out.push(path.to_owned());
        }
    }
    out
}

impl Inventory {
    pub(crate) fn load(root: &Path) -> Result<Self> {
        let read = |rel: &str| {
            std::fs::read_to_string(root.join(rel)).with_context(|| format!("reading {rel}"))
        };
        Ok(Self {
            labels: label_patterns(&read(LABELS)?)?,
            kinds: document_kinds(&read(KINDS)?)?,
            routes: routes(&read(ROUTER)?),
        })
    }

    /// The names a literal window-kind list would hold (rule (a)): every
    /// document kind and every label's stem.
    pub(crate) fn literal_kinds(&self) -> BTreeSet<String> {
        self.kinds
            .iter()
            .cloned()
            .chain(self.labels.iter().map(|l| stem(l).to_owned()))
            .collect()
    }

    /// Rule (b) hits: every window kind, label or route no e2e file
    /// reaches and [`EXEMPT`] does not list, and every stale exemption.
    pub(crate) fn unreached(&self, files: &[E2eFile]) -> Vec<String> {
        self.unreached_with(files, EXEMPT)
    }

    pub(crate) fn unreached_with(&self, files: &[E2eFile], exempt: &[(&str, &str)]) -> Vec<String> {
        // An object key (`"group-chat": …`, a table typed over the app's
        // `WindowKind`) names a kind without reaching it.
        let strings: BTreeSet<&str> = files
            .iter()
            .flat_map(|f| {
                let t = &f.toks;
                (0..t.len()).filter_map(move |i| {
                    let key = t.get(i + 1).is_some_and(|n| n.is(':'))
                        && i.checked_sub(1)
                            .is_some_and(|p| t[p].is('{') || t[p].is(','));
                    if key {
                        None
                    } else {
                        t[i].str()
                    }
                })
            })
            .collect();
        let label_hit = |p: &str| match p.strip_suffix('*') {
            Some(prefix) => strings.iter().any(|s| s.starts_with(prefix)),
            None => strings.contains(p),
        };
        let kind_hit = |k: &str| {
            let attr = format!("data-window=\"{k}\"");
            let prefix = format!("{k}-");
            strings
                .iter()
                .any(|s| *s == k || s.contains(&attr) || s.starts_with(&prefix))
        };
        let mut targets: Vec<(String, bool)> = Vec::new();
        for l in &self.labels {
            targets.push((format!("label:{l}"), label_hit(l)));
        }
        for k in &self.kinds {
            targets.push((format!("kind:{k}"), kind_hit(k)));
        }
        let mut hits = Vec::new();
        for r in &self.routes {
            let name = r.trim_matches('/');
            let label = self.labels.iter().find(|l| stem(l) == name);
            let kind = self.kinds.iter().find(|k| *k == name);
            if label.is_none() && kind.is_none() {
                hits.push(format!(
                    "{ROUTER}: route `{r}` has no window label ({LABELS}) or kind ({KINDS}) of its name"
                ));
                continue;
            }
            let reached = label.is_some_and(|l| label_hit(l)) || kind.is_some_and(|k| kind_hit(k));
            targets.push((format!("route:{r}"), reached));
        }
        for (key, reached) in &targets {
            let listed = exempt.iter().find(|(k, _)| k == key);
            match (reached, listed) {
                (false, None) => hits.push(format!(
                    "`{key}` is reached by no e2e spec: drive it, or add it to EXEMPT \
                     (xtask/src/e2e_parity_windows.rs) with the reason"
                )),
                (true, Some(_)) => hits.push(format!(
                    "`{key}` is exempt but an e2e file reaches it: remove its EXEMPT entry"
                )),
                _ => {}
            }
        }
        for (key, reason) in exempt {
            if reason.trim().is_empty() {
                hits.push(format!("EXEMPT `{key}` gives no reason"));
            }
            if !targets.iter().any(|(k, _)| k == key) {
                hits.push(format!(
                    "EXEMPT `{key}` names no window the app defines: remove it"
                ));
            }
        }
        hits
    }
}

/// A label pattern's name: `chat-*` → `chat`.
fn stem(pattern: &str) -> &str {
    pattern.trim_end_matches('*').trim_end_matches('-')
}

#[cfg(test)]
#[path = "e2e_parity_windows_tests.rs"]
mod tests;
