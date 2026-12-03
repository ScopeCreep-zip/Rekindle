//! The whole validator pipeline in one call (plan E7.7.1 "Validator
//! pipeline"): steps 1–7 in order, the first failure aborting with its
//! typed refusal, so nothing is partly applied.
//!
//! This is what the `rekindle-skin-helper` process runs on the bytes it
//! reads; the Host reaches it through [`crate::helper::validate`], never
//! in its own process.

use std::collections::BTreeMap;

use rekindle_types::dto::skin::{SkinError, SkinManifest, SkinRule, TokenValue};

use crate::images::PngEncoding;
use crate::output::{self, Canonical};
use crate::registry::{resolve, Base, TokenEntry, ENTRIES};
use crate::{access, images, manifest, package, regions, shape, sounds, tokens};

/// A variant whose token file the package lacks.
fn missing(tokens: &str) -> SkinError {
    SkinError::new(
        tokens,
        SkinRule::MissingEntry {
            field: "variants.tokens".to_owned(),
        },
    )
}

/// Validates the package `bytes` and returns its canonical package:
/// 1. the outer size and the strict zip walk; 2. the manifest and its
///    text rules; 3. every variant's tokens; 4. the images; 5. the sounds,
///    then each window's frame layout (plan SK0 S1);
///    6. accessibility, anti-spoofing and text over every region on each
///    variant after the defaults merge, and every status icon against the
///    rules its status colour meets; 7. the canonical output.
///
/// # Errors
/// The first rule the package breaks, naming the entry.
pub fn run(bytes: &[u8]) -> Result<Canonical, SkinError> {
    run_on(bytes, ENTRIES)
}

/// [`run`] with the tokens resolved and checked over `table` alone.
///
/// # Errors
/// The first rule the package breaks, naming the entry.
pub fn run_on(bytes: &[u8], table: &[TokenEntry]) -> Result<Canonical, SkinError> {
    let checked = check(bytes, table, PngEncoding::Canonical, &|_| false)?;
    output::package(
        &checked.manifest,
        &checked.tokens,
        &checked.images,
        &checked.sounds,
    )
}

/// Test a candidate's rules before encoding PNGs and writing the final pack.
pub(crate) fn check_trial(bytes: &[u8], table: &[TokenEntry]) -> Result<(), SkinError> {
    check(bytes, table, PngEncoding::Trial, &|_| false).map(|_| ())
}

/// [`check_trial`] passing over every refusal `skip` names: the import's
/// base walk leaves the pairs of the roles it derives after it to the
/// dialog walk (`import::walk::settle`).
pub(crate) fn check_trial_except(
    bytes: &[u8],
    table: &[TokenEntry],
    skip: &dyn Fn(&SkinRule) -> bool,
) -> Result<(), SkinError> {
    check(bytes, table, PngEncoding::Trial, skip).map(|_| ())
}

struct Checked {
    manifest: SkinManifest,
    tokens: BTreeMap<String, BTreeMap<String, TokenValue>>,
    images: BTreeMap<String, Vec<u8>>,
    sounds: BTreeMap<String, Vec<u8>>,
}

fn check(
    bytes: &[u8],
    table: &[TokenEntry],
    png: PngEncoding,
    skip: &dyn Fn(&SkinRule) -> bool,
) -> Result<Checked, SkinError> {
    let package = package::read(bytes)?;
    let manifest = manifest::parse(&package)?;
    let mut parsed = BTreeMap::new();
    for v in &manifest.variants {
        let file = package.get(&v.tokens).ok_or_else(|| missing(&v.tokens))?;
        parsed.insert(v.tokens.clone(), tokens::parse(&v.tokens, file)?);
    }
    let images = images::validate_with(&package, &manifest, png)?;
    let sounds = sounds::validate(&package, &manifest)?;
    // The served form is what is checked: a pack whose tree leaves no room
    // for the Host's placements is refused (design `sk2a` §3). What is
    // written is the author's manifest, so the package stays its own.
    let mut served = manifest.clone();
    // The Disabled copies the serve draws are checked with the art they
    // are drawn as, never written into the package.
    let mut drawn = images.clone();
    drawn.extend(manifest::place(&mut served, &package)?);
    shape::check(&served, &drawn)?;
    for v in &manifest.variants {
        let skin = parsed.get(&v.tokens).ok_or_else(|| missing(&v.tokens))?;
        let base = Base::of(v.base, v.contrast);
        let resolved = resolve(table, base, skin);
        if let Some(rule) = access::failures(base, &resolved)
            .into_iter()
            .find(|r| !skip(r))
        {
            return Err(SkinError::new(&v.tokens, rule));
        }
        let kept = |r: Result<(), SkinError>| match r {
            Err(e) if skip(&e.rule) => Ok(()),
            r => r,
        };
        kept(regions::validate(&served, &images, &resolved))?;
        kept(access::icons::validate(&served, &images, base, &resolved))?;
    }
    Ok(Checked {
        manifest,
        tokens: parsed,
        images,
        sounds,
    })
}

#[cfg(test)]
#[path = "validate_tests.rs"]
mod tests;
