//! `check-e2e-parity` rule (d), outcome rows: every Host skin action has a
//! declared, observable outcome the real-app clickables walk checks a
//! press against (plan item 15).
//!
//! It reads:
//!
//! - the action registry, `pub enum SkinAction` in [`ACTIONS`] (the ids
//!   `crates/rekindle-node/src/host/skin/actions.rs` maps);
//! - the outcome table, [`OUTCOMES`]: `fn outcome` must name every variant
//!   in an arm of its own, with no wildcard arm (the exhaustive match the
//!   compiler already holds it to, kept honest against a `_ =>`);
//! - the served table, [`OUTCOME_TABLE`]: `fn samples`, the actions
//!   `table()` serves, must hold every variant, or the served table has no
//!   row for it and the walk's oracle answers nothing for that action;
//! - the walk's oracle, [`ORACLE`]: it must read the served table, over
//!   [`OUTCOMES_ROUTE`] (whose route rule (e) checks the WebDriver build
//!   serves).

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::{anyhow, Context, Result};
use quote::ToTokens;
use syn::visit::Visit;

pub(crate) const ACTIONS: &str = "crates/rekindle-types/src/dto/skin_action.rs";
pub(crate) const OUTCOMES: &str = "crates/rekindle-node/src/host/skin/outcomes.rs";
pub(crate) const OUTCOME_TABLE: &str = "crates/rekindle-node/src/host/skin/outcome_table.rs";
pub(crate) const ORACLE: &str = "e2e/app/clickables.ts";
pub(crate) const OUTCOMES_ROUTE: &str = "/wdio/skin-outcomes";

/// The variants of `pub enum SkinAction` in `src`.
pub(crate) fn actions(src: &str) -> Result<Vec<String>> {
    let file = syn::parse_file(src).map_err(|e| anyhow!("{ACTIONS}: {e}"))?;
    file.items
        .iter()
        .find_map(|item| match item {
            syn::Item::Enum(e) if e.ident == "SkinAction" => {
                Some(e.variants.iter().map(|v| v.ident.to_string()).collect())
            }
            _ => None,
        })
        .ok_or_else(|| anyhow!("{ACTIONS}: no `enum SkinAction`"))
}

/// The `fn name` of `file`.
fn function<'f>(file: &'f syn::File, name: &str) -> Option<&'f syn::ItemFn> {
    file.items.iter().find_map(|item| match item {
        syn::Item::Fn(f) if f.sig.ident == name => Some(f),
        _ => None,
    })
}

/// The variants `tokens` names as `A::X` or `SkinAction::X`.
fn named(tokens: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for prefix in ["A :: ", "SkinAction :: "] {
        for (at, _) in tokens.match_indices(prefix) {
            let before = tokens[..at].chars().next_back();
            if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                continue;
            }
            let rest = &tokens[at + prefix.len()..];
            let ident: String = rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            out.insert(ident);
        }
    }
    out
}

/// Every `match` arm pattern in a function, and whether any is a wildcard.
#[derive(Default)]
struct Arms {
    patterns: String,
    wildcard: bool,
}

impl<'ast> Visit<'ast> for Arms {
    fn visit_arm(&mut self, arm: &'ast syn::Arm) {
        let pats: Vec<&syn::Pat> = match &arm.pat {
            syn::Pat::Or(or) => or.cases.iter().collect(),
            p => vec![p],
        };
        if pats.iter().any(|p| matches!(p, syn::Pat::Wild(_))) {
            self.wildcard = true;
        }
        self.patterns
            .push_str(&arm.pat.to_token_stream().to_string());
        self.patterns.push('\n');
        syn::visit::visit_arm(self, arm);
    }
}

/// The sources rule (d) reads.
pub(crate) struct Sources<'s> {
    /// [`OUTCOMES`]: `fn outcome`.
    pub(crate) outcomes: &'s str,
    /// [`OUTCOME_TABLE`]: `fn samples`.
    pub(crate) table: &'s str,
    /// [`ORACLE`].
    pub(crate) oracle: &'s str,
}

/// Rule (d) hits for the action variants `actions` over `src`.
pub(crate) fn missing(actions: &[String], src: &Sources<'_>) -> Result<Vec<String>> {
    let file = syn::parse_file(src.outcomes).map_err(|e| anyhow!("{OUTCOMES}: {e}"))?;
    let outcome = function(&file, "outcome")
        .ok_or_else(|| anyhow!("{OUTCOMES}: no `fn outcome` (the action→outcome match)"))?;
    let table = syn::parse_file(src.table).map_err(|e| anyhow!("{OUTCOME_TABLE}: {e}"))?;
    let samples = function(&table, "samples").ok_or_else(|| {
        anyhow!("{OUTCOME_TABLE}: no `fn samples` (the actions `table()` serves)")
    })?;
    let mut arms = Arms::default();
    arms.visit_item_fn(outcome);
    let in_arms = named(&arms.patterns);
    let served = named(&samples.block.to_token_stream().to_string());
    let mut hits = Vec::new();
    if arms.wildcard {
        hits.push(format!(
            "{OUTCOMES}: `fn outcome` has a wildcard arm: name each action, so a new one needs its row"
        ));
    }
    for a in actions {
        if !in_arms.contains(a) {
            hits.push(format!(
                "{OUTCOMES}: `fn outcome` has no arm naming `SkinAction::{a}`"
            ));
        }
        if !served.contains(a) {
            hits.push(format!(
                "{OUTCOME_TABLE}: `fn samples` lacks `SkinAction::{a}`, so the served table has no row for it"
            ));
        }
    }
    if !src.oracle.contains(OUTCOMES_ROUTE) {
        hits.push(format!(
            "{ORACLE}: the clickables oracle does not read the served outcome table \
             ({OUTCOMES_ROUTE}); `oracle` must look each pressed action up in it"
        ));
    }
    Ok(hits)
}

/// Rule (d) over the tree.
pub(crate) fn check(root: &Path) -> Result<Vec<String>> {
    let read = |rel: &str| {
        std::fs::read_to_string(root.join(rel)).with_context(|| format!("reading {rel}"))
    };
    let absent: Vec<String> = [OUTCOMES, OUTCOME_TABLE]
        .iter()
        .filter(|rel| !root.join(rel).is_file())
        .map(|rel| {
            format!(
                "{rel} is missing: every SkinAction needs a declared outcome row (`fn outcome` \
                 in {OUTCOMES}) and a served one (`fn samples` in {OUTCOME_TABLE}, on \
                 {OUTCOMES_ROUTE}; plan item 15 (b))"
            )
        })
        .collect();
    if !absent.is_empty() {
        return Ok(absent);
    }
    let (outcomes, table, oracle) = (read(OUTCOMES)?, read(OUTCOME_TABLE)?, read(ORACLE)?);
    missing(
        &actions(&read(ACTIONS)?)?,
        &Sources {
            outcomes: &outcomes,
            table: &table,
            oracle: &oracle,
        },
    )
}

#[cfg(test)]
#[path = "e2e_parity_outcomes_tests.rs"]
mod tests;
