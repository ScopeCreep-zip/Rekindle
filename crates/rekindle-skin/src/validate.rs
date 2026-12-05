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
use crate::package::Package;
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
    let package = package::read(bytes)?;
    let manifest = manifest::parse(&package)?;
    canonical(&package, &manifest, table, None)
}

type Files = BTreeMap<String, Vec<u8>>;

/// The served layout and the files its placements generate.
struct Layout {
    served: SkinManifest,
    made: Files,
    sounds: Files,
}

impl Layout {
    fn check(&self, images: &Files) -> Result<(), SkinError> {
        let mut drawn = images.clone();
        drawn.extend(self.made.clone());
        shape::check(&self.served, &drawn)
    }
}

fn canonical(
    package: &Package<'_>,
    manifest: &SkinManifest,
    table: &[TokenEntry],
    trial: Option<TrialArt>,
) -> Result<Canonical, SkinError> {
    let tokens = parse_tokens(package, manifest)?;
    let images = images::validate_with(package, manifest, PngEncoding::Canonical)?;
    let (layout, shape_checked) = match trial {
        Some(trial) => (trial.layout, trial.images == images),
        None => (place(package, manifest)?, false),
    };
    // Duplicate paint is checked by comparing encoded image bytes. A
    // canonical encoding that differs from the trial needs its own check.
    if !shape_checked {
        layout.check(&images)?;
    }
    colours(manifest, &tokens, &layout.served, &images, table, &|_| {
        false
    })?;
    output::package(manifest, &tokens, &images, &layout.sounds)
}

/// Every variant's token file, parsed.
fn parse_tokens(
    package: &Package<'_>,
    manifest: &SkinManifest,
) -> Result<BTreeMap<String, BTreeMap<String, TokenValue>>, SkinError> {
    let mut parsed = BTreeMap::new();
    for v in &manifest.variants {
        let file = package.get(&v.tokens).ok_or_else(|| missing(&v.tokens))?;
        parsed.insert(v.tokens.clone(), tokens::parse(&v.tokens, file)?);
    }
    Ok(parsed)
}

/// The sounds and Host placements. The served manifest is checked, and
/// the author's original manifest is the one written to the package.
fn place(package: &Package<'_>, manifest: &SkinManifest) -> Result<Layout, SkinError> {
    let sounds = sounds::validate(package, manifest)?;
    let mut served = manifest.clone();
    let made = manifest::place(&mut served, package)?;
    Ok(Layout {
        served,
        made,
        sounds,
    })
}

/// Step 6 on each variant, passing over every refusal `skip` names.
fn colours(
    manifest: &SkinManifest,
    parsed: &BTreeMap<String, BTreeMap<String, TokenValue>>,
    served: &SkinManifest,
    images: &Files,
    table: &[TokenEntry],
    skip: &dyn Fn(&SkinRule) -> bool,
) -> Result<(), SkinError> {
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
        kept(regions::validate(served, images, &resolved))?;
        kept(access::icons::validate(served, images, base, &resolved))?;
    }
    Ok(())
}

#[path = "validate_shared.rs"]
mod shared;
use shared::TrialArt;
pub(crate) use shared::WalkCheck;

#[cfg(test)]
#[path = "validate_tests.rs"]
mod tests;
