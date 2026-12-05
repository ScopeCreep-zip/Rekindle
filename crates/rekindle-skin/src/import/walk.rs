//! The minimal Oklab-lightness walk (plan E7.7.3: "a built-in that fails
//! the validator is adjusted by the editor's minimal Oklab-lightness walk
//! per failing pair, every change recorded"; there is no exception for our
//! own skin).
//!
//! The validator is the oracle: each candidate runs its rules before the
//! final canonical output; on a contrast refusal the colour the skin may set
//! (the text token, or its ground when the text is a fixed role) keeps
//! its Oklab a and b and moves its lightness away from the other colour,
//! the smallest move (bisected to 2⁻²⁰ of the way, [`crate::lightness`])
//! after which the validator no longer names that pair. Repeated until the
//! package passes. This base walk never crosses through the other colour;
//! only the dialog walk ([`dialog_walk`]) does, and it moves only dialog
//! roles (ST1 ruling 1, lead round 4 c).

use std::collections::{BTreeMap, BTreeSet};

use rekindle_types::dto::skin::{SkinError, SkinRule, TokenValue};

use super::ImportError;
use crate::access::{self, scaled, semantic};
use crate::colour;
use crate::lightness;
pub use crate::lightness::{color, walk as lightness_walk};
use crate::output::Canonical;
pub use crate::registry::dialog_walk::Change;
use crate::registry::dialog_walk::{self, ground_parts};
use crate::registry::{
    body_roles, dialog, entry_in, pack_link, pack_roles, resolve_unwalked, Base, Class, TokenType,
    BASE_TABLE, ENTRIES,
};
use crate::validate;

/// The base walk's limit of changes (the dialog walk has its own).
const MAX_CHANGES: usize = 64;

fn rgb_of(v: &TokenValue) -> Option<[u8; 3]> {
    match v {
        TokenValue::Color { r, g, b, .. } => Some([*r, *g, *b]),
        _ => None,
    }
}

fn colour_of(tokens: &BTreeMap<String, TokenValue>, base: Base, id: &str) -> Option<[u8; 3]> {
    resolve_unwalked(ENTRIES, base, tokens)
        .into_iter()
        .find(|(e, _)| e.id == id)
        .and_then(|(_, v)| rgb_of(&v))
}

fn settable(id: &str) -> bool {
    entry_in(ENTRIES, id).is_some_and(|e| e.class == Class::Themeable && e.ty == TokenType::Color)
}

/// The pair a refusal names: (rule, fg, ground, measured, required).
fn pair_of(rule: &SkinRule) -> Option<(String, String, String, u32, u32)> {
    match rule {
        SkinRule::Contrast {
            rule,
            token,
            ground,
            measured_x100,
            required_x100,
        } => Some((
            rule.clone(),
            token.clone(),
            ground.clone(),
            *measured_x100,
            *required_x100,
        )),
        SkinRule::TextOverBitmap {
            region,
            token,
            measured_x100,
            required_x100,
            ..
        } => Some((
            "F83".to_owned(),
            token.clone(),
            region.clone(),
            *measured_x100,
            *required_x100,
        )),
        _ => None,
    }
}

fn ratio_x100(a: [u8; 3], b: [u8; 3]) -> u32 {
    scaled(colour::contrast(a, b), 100.0)
}

/// Whether the danger fill stays apart from the accent fill (D1-D3) in
/// `tokens`: a lightness move that breaks it is no settlement, since the
/// walk settles contrast pairs only.
pub(crate) fn keeps_danger_apart(tokens: &BTreeMap<String, TokenValue>, base: Base) -> bool {
    match (
        colour_of(tokens, base, "danger.fill"),
        colour_of(tokens, base, "accent.fill"),
    ) {
        (Some(d), Some(a)) => access::danger_failures(d, a).is_empty(),
        _ => true,
    }
}

/// Whether refusal `r` names a pack role in `lacking`: its text or a
/// colour of its ground, or (D1-D3) the accent or danger fill.
fn names_lacking(r: &SkinRule, lacking: &BTreeSet<&'static str>) -> bool {
    match r {
        SkinRule::DangerNotRed { .. } | SkinRule::AccentIsRed { .. } => {
            lacking.contains("accent.fill") || lacking.contains("danger.fill")
        }
        SkinRule::TooClose { a, b, .. } => {
            lacking.contains(a.as_str()) || lacking.contains(b.as_str())
        }
        _ => pair_of(r).is_some_and(|(_, fg, ground, _, _)| {
            lacking.contains(fg.as_str())
                || ground_parts(&ground).iter().any(|p| lacking.contains(p))
        }),
    }
}

/// A refusal the walk cannot settle: the validator's error and why the walk
/// stopped. A user import keeps it as a draft failure with no suggestion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unsettled {
    pub error: SkinError,
    pub why: String,
}

/// Where [`settle`] stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WalkResult {
    /// The package passes, with every change made.
    Passed(Canonical),
    /// A refusal the walk cannot settle; the changes before it still stand.
    Unsettled(Unsettled),
}

/// The token the skin sets for `id`: `id` itself when the skin sets it or
/// it derives from nothing, else (a derived token the skin omits, such as
/// `bg.dark` following `bg.primary`) the first source of its derivation the
/// skin sets, else `id` (which then takes its base default). `None` when
/// the skin may not set `id`.
fn owner(id: &str, tokens: &BTreeMap<String, TokenValue>) -> Option<String> {
    let e = entry_in(ENTRIES, id).filter(|_| settable(id))?;
    let source = e
        .derivation
        .filter(|_| !tokens.contains_key(id))
        .and_then(|d| {
            d.sources()
                .into_iter()
                .find(|s| tokens.contains_key(*s) && settable(s))
        });
    Some(source.unwrap_or(id).to_owned())
}

/// What the walk may move to fix `fg` on `ground`, in order, each with the
/// colour it moves away from: the text token itself, then the opaque ground
/// beneath a tint, then (when the text is a fixed role or a pack role,
/// [`pack_roles`]) the ground's tints. A derived colour the skin omits is
/// moved through the colour it follows (plan E7.7.7 e777n: white on
/// `status.online 60% over bg.dark` moves the skin's `bg.primary`).
pub(crate) fn targets(
    fg: &str,
    ground: &str,
    tokens: &BTreeMap<String, TokenValue>,
) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut push = |target: Option<String>, other: &str| {
        if let Some(t) = target.filter(|t| !out.iter().any(|(o, _)| o == t)) {
            out.push((t, other.to_owned()));
        }
    };
    let parts = ground_parts(ground);
    if settable(fg) {
        push(Some(fg.to_owned()), ground);
        if parts.len() > 1 {
            push(owner(parts[0], tokens), fg);
        }
    }
    // Text on a fill (a fixed role, or a pack role the fills were chosen
    // to carry), or a semantic role, which moves only inside its hue's
    // band: the fill itself and its tints may move too.
    if !settable(fg) || pack_roles::is_role(fg) || semantic::sector(fg).is_some() {
        let mut order = parts;
        // A semantic text's own outer tint (the status colour under a hover)
        // moves last: its grounds give way before a status colour that
        // other pairs hold.
        if semantic::sector(fg).is_some() && order.len() > 2 {
            let outer = order.remove(1);
            order.push(outer);
        }
        for part in order {
            push(owner(part, tokens), fg);
        }
    }
    out
}

/// The first of [`targets`], or `None` when the pair has no colour the
/// skin may set.
pub(crate) fn target_of(
    fg: &str,
    ground: &str,
    tokens: &BTreeMap<String, TokenValue>,
) -> Option<(String, String)> {
    targets(fg, ground, tokens).into_iter().next()
}

/// Builds with `build`, validates, and walks every failing pair until the
/// package passes or a refusal cannot be settled: the base walk with every
/// dialog role held out and passing over the pairs of the pack roles the
/// pack lacks, then those pack roles ([`pack_roles::derive`]) and the
/// dialog roles the pack does not name derived from the settled base, then
/// the dialog walk (ST1 rulings 1, 2), which moves only those derived
/// roles and the dialog roles, and the validator over every row.
///
/// # Errors
/// What `build` returns.
pub fn settle(
    tokens: &mut BTreeMap<String, TokenValue>,
    base: Base,
    build: impl Fn(&BTreeMap<String, TokenValue>) -> Result<Vec<u8>, ImportError>,
) -> Result<(WalkResult, Vec<Change>), ImportError> {
    let mut changes = Vec::new();
    let mut checks = validate::WalkCheck::default();
    // The grounds and body text the pack lacks are its own (roles slice 2
    // item 6), walked with it; its presence and mention tones are read from
    // the pack roles, so they are lacking with them until then.
    body_roles::grounds(tokens);
    // The pack roles the pack does not name are derived after the base
    // walk, from its settled colours, and settled with the dialog roles
    // (PR #54 item 12b): the base walk passes over their pairs, so no
    // registry default is walked into the package.
    let lacking: BTreeSet<&'static str> = pack_roles::PACK_ROLES
        .into_iter()
        .chain(body_roles::TONES)
        .filter(|r| !tokens.contains_key(*r))
        .collect();
    let held: BTreeMap<String, TokenValue> = tokens
        .iter()
        .filter(|(id, _)| dialog::is_role(id))
        .map(|(id, v)| (id.clone(), v.clone()))
        .collect();
    tokens.retain(|id, _| !dialog::is_role(id));
    let guard = lacking.contains("accent.fill") || lacking.contains("danger.fill");
    let based = walk(
        tokens,
        base,
        &build,
        &mut checks,
        &mut changes,
        &lacking,
        guard,
    )?;
    if let Err(unsettled) = based {
        tokens.extend(held);
        return Ok((WalkResult::Unsettled(unsettled), changes));
    }
    // Then the derived roles, walked with the pack's colours as the base
    // walk walks every base row (a fill under text it cannot carry moves);
    // a pair of theirs it cannot settle is left to the dialog walk, which
    // also moves through the other colour.
    pack_roles::derive(tokens, base);
    body_roles::tones(tokens);
    // A derived semantic colour starts as its hue (roles slice 2 item 6:
    // Combat's success fill took its dark-green text, #002e00, which reads
    // as black); the walks then keep it in its band.
    for (id, _) in semantic::SEMANTIC_ROLES {
        if let (true, Some(TokenValue::Color { r, g, b, .. })) =
            (lacking.contains(id), tokens.get(id))
        {
            let c = semantic::clamp(id, [*r, *g, *b]);
            tokens.insert(id.to_owned(), color(c));
        }
    }
    let rederived = walk(
        tokens,
        base,
        &build,
        &mut checks,
        &mut changes,
        &BTreeSet::new(),
        guard,
    )?;
    tokens.extend(held);
    if let Err(unsettled) = rederived {
        if !names_lacking(&unsettled.error.rule, &lacking) {
            return Ok((WalkResult::Unsettled(unsettled), changes));
        }
    }
    dialog::fill(tokens, base);
    let movable = |id: &str| dialog::is_role(id) || lacking.contains(id);
    let dialogs = dialog_walk::settle(tokens, base, &movable);
    changes.extend(dialogs.changes);
    let result = match checks.finish(&build(tokens)?) {
        Ok(c) => WalkResult::Passed(c),
        Err(error) => WalkResult::Unsettled(Unsettled {
            error,
            why: dialogs.unsettled.unwrap_or_else(|| {
                "the pair names no dialog role, and the dialog walk moves no pack colour".to_owned()
            }),
        }),
    };
    Ok((result, changes))
}

/// The base walk over the base rows ([`BASE_TABLE`]) until the package
/// passes them or a refusal cannot be settled, passing over every refusal
/// that names a pack role the pack lacks ([`names_lacking`]): those roles
/// are derived after it, from the settled colours. With `guard`, a move
/// must keep the danger fill apart from the accent (D1-D3) where it was:
/// set when either is derived, since the derivation chose them apart; two
/// colours the pack named are the pack's to keep apart.
fn walk(
    tokens: &mut BTreeMap<String, TokenValue>,
    base: Base,
    build: &impl Fn(&BTreeMap<String, TokenValue>) -> Result<Vec<u8>, ImportError>,
    checks: &mut validate::WalkCheck,
    changes: &mut Vec<Change>,
    lacking: &BTreeSet<&'static str>,
    guard: bool,
) -> Result<Result<(), Unsettled>, ImportError> {
    let skip = |r: &SkinRule| names_lacking(r, lacking);
    let mut check = |bytes: &[u8]| checks.trial(bytes, BASE_TABLE, &skip);
    loop {
        let err = match check(&build(tokens)?) {
            Ok(()) => return Ok(Ok(())),
            Err(e) => e,
        };
        let stop = |why: &str| {
            Err(Unsettled {
                error: err.clone(),
                why: why.to_owned(),
            })
        };
        let Some((rule, fg, ground, before, required)) = pair_of(&err.rule) else {
            return Ok(stop("not a contrast pair"));
        };
        if changes.len() >= MAX_CHANGES {
            return Ok(stop("the walk made its limit of changes"));
        }
        let tries = targets(&fg, &ground, tokens);
        if tries.is_empty() {
            return Ok(stop("neither colour of the pair is a token the skin sets"));
        }
        let same = |e: &SkinError| {
            pair_of(&e.rule).is_some_and(|(r, f, g, _, _)| r == rule && f == fg && g == ground)
        };
        let mut found = None;
        for (target, other) in tries {
            let Some(original) = colour_of(tokens, base, &target) else {
                return Ok(stop("the token is not a resolved colour"));
            };
            // Away from the other colour; text on an image region goes away
            // from the base's ground.
            let up = colour_of(tokens, base, &other)
                .map_or(matches!(base, Base::Dark | Base::HcDark), |o| {
                    colour::luminance(original) >= colour::luminance(o)
                });
            let mut trial = tokens.clone();
            let apart = guard && keeps_danger_apart(tokens, base);
            let partner = pack_link::partner(&target).and_then(|p| colour_of(tokens, base, p));
            let mut passes = |c: [u8; 3]| {
                if !semantic::holds(&target, c)
                    || partner.is_some_and(|o| !pack_link::step_keeps_apart(original, c, o))
                {
                    return Ok(false);
                }
                trial.insert(target.clone(), color(c));
                Ok(match check(&build(&trial)?) {
                    Ok(()) => true,
                    Err(e) => !same(&e),
                })
            };
            // A semantic role walks only inside the band where it reads as
            // its hue (`access::semantic`), then gives way to its ground.
            let walked = match semantic::bound(&target, original, up) {
                // The link and the body text end where they would come
                // within D2's distance of each other.
                semantic::HueBound::Free => {
                    match partner.and_then(|o| pack_link::apart_end(original, o, up)) {
                        Some(end) => lightness::walk_to(original, end, &mut passes)?,
                        None => lightness_walk(original, up, &mut passes)?,
                    }
                }
                semantic::HueBound::To(end) => lightness::walk_to(original, end, &mut passes)?,
                semantic::HueBound::Stuck => None,
            };
            // The guard is checked on the settled colour, not on the walk's
            // way (its far end may sit on the danger fill while the nearest
            // passing lightness stays apart).
            if let Some(new) = walked {
                trial.insert(target.clone(), color(new));
                if apart && !keeps_danger_apart(&trial, base) {
                    continue;
                }
                // A move back to a colour this walk already moved the token
                // from is a cycle (two pairs pulling one tint apart), never
                // progress: the next target settles the pair instead.
                let cycles = changes
                    .iter()
                    .any(|c| c.token == target && c.original == new);
                if cycles {
                    continue;
                }
                found = Some((target, original, new));
                break;
            }
        }
        let Some((target, original, new)) = found else {
            let why = format!("no lightness of {fg} or its ground passes {rule} on {ground}");
            return Ok(stop(&why));
        };
        tokens.insert(target.clone(), color(new));
        let after_x100 = colour_of(tokens, base, &fg)
            .zip(colour_of(tokens, base, &ground))
            .map(|(f, g)| ratio_x100(f, g));
        changes.push(Change {
            token: target,
            rule,
            fg,
            ground,
            original,
            new,
            before_x100: before,
            after_x100,
            required_x100: required,
        });
    }
}
