//! `check-e2e-parity` rule (e), spec drift: what an e2e file calls in the
//! app must still exist there.
//!
//! - A Tauri command, `invoke("name")` (through `__TAURI_INTERNALS__` or a
//!   destructured `invoke`): registered in `src-tauri/src/invoke.rs` or
//!   granted as a plugin command (the list `check-isolation-commands`
//!   builds).
//! - A WebDriver hook, any string naming `/wdio/<name>` (alone or in a
//!   URL): routed by the
//!   WebDriver build (`.route("/wdio/…")` in `src-tauri/src` or the
//!   vendored driver).
//! - An event channel, any `"<name>-event"` string: demultiplexed by
//!   `src/ipc/channels/subscriptions.ts`.
//!
//! Only literal names are checked; a name built at run time is not seen.

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::{Context, Result};

use crate::e2e_parity::E2eFile;
use crate::e2e_parity_lex::{tokens, Token, HOLE};
use crate::walk_source_files;

pub(crate) const ROUTE_DIRS: [&str; 2] = [
    "src-tauri/src",
    "crates/vendor/tauri-plugin-wdio-webdriver/src",
];
pub(crate) const SUBSCRIPTIONS: &str = "src/ipc/channels/subscriptions.ts";

/// What the app answers.
#[derive(Debug, Default)]
pub(crate) struct Registry {
    pub(crate) commands: BTreeSet<String>,
    pub(crate) routes: BTreeSet<String>,
    pub(crate) channels: BTreeSet<String>,
}

/// Every `"/wdio/<name>"` literal in `src`.
pub(crate) fn wdio_routes(src: &str) -> BTreeSet<String> {
    src.match_indices("\"/wdio/")
        .filter_map(|(at, _)| {
            let rest = &src[at + 1..];
            let end = rest.find('"')?;
            Some(rest[..end].to_owned())
        })
        .collect()
}

/// The `/wdio/<name>` route a string names (alone or inside a URL), unless
/// the name is built at run time.
pub(crate) fn wdio_route(s: &str) -> Option<String> {
    let at = s.find("/wdio/")?;
    let rest = &s[at + "/wdio/".len()..];
    let name: String = rest
        .chars()
        .take_while(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '-')
        .collect();
    let built = rest[name.len()..].starts_with(HOLE);
    (!name.is_empty() && !built).then(|| format!("/wdio/{name}"))
}

fn is_channel(s: &str) -> bool {
    s.ends_with("-event")
        && s.len() > "-event".len()
        && s.chars().all(|c| c.is_ascii_lowercase() || c == '-')
}

/// The channel names `subscriptions.ts` subscribes to.
pub(crate) fn channels(src: &str) -> BTreeSet<String> {
    tokens(src)
        .iter()
        .filter_map(Token::str)
        .filter(|s| is_channel(s))
        .map(str::to_owned)
        .collect()
}

impl Registry {
    pub(crate) fn load(root: &Path) -> Result<Self> {
        let mut routes = BTreeSet::new();
        for dir in ROUTE_DIRS {
            for path in walk_source_files(&root.join(dir), &["rs"])? {
                let src = std::fs::read_to_string(&path)
                    .with_context(|| format!("reading {}", path.display()))?;
                if src.contains(".route(") {
                    routes.extend(wdio_routes(&src));
                }
            }
        }
        let subs = std::fs::read_to_string(root.join(SUBSCRIPTIONS))
            .with_context(|| format!("reading {SUBSCRIPTIONS}"))?;
        Ok(Self {
            commands: crate::gen_isolation_commands::commands(root)?,
            routes,
            channels: channels(&subs),
        })
    }

    /// Rule (e) hits over `files`.
    pub(crate) fn drift(&self, files: &[E2eFile]) -> Vec<String> {
        let mut hits = Vec::new();
        for f in files {
            let toks = &f.toks;
            for (i, t) in toks.iter().enumerate() {
                if t.ident() == Some("invoke") && toks.get(i + 1).is_some_and(|n| n.is('(')) {
                    if let Some(cmd) = toks.get(i + 2).and_then(Token::str) {
                        if !cmd.contains(HOLE) && !self.commands.contains(cmd) {
                            hits.push(format!(
                                "{}:{}  invokes `{cmd}`, which src-tauri/src/invoke.rs does not register",
                                f.rel, t.line
                            ));
                        }
                    }
                }
                let Some(s) = t.str() else { continue };
                if let Some(route) = wdio_route(s) {
                    if !self.routes.contains(&route) {
                        hits.push(format!(
                            "{}:{}  posts to `{route}`, which the WebDriver build does not route",
                            f.rel, t.line
                        ));
                    }
                }
                if is_channel(s) && !self.channels.contains(s) {
                    hits.push(format!(
                        "{}:{}  names channel `{s}`, which {SUBSCRIPTIONS} does not demultiplex",
                        f.rel, t.line
                    ));
                }
            }
        }
        hits
    }
}

#[cfg(test)]
#[path = "e2e_parity_drift_tests.rs"]
mod tests;
