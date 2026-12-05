//! Validator state owned by one import colour walk.

use std::collections::BTreeSet;

use rekindle_types::dto::skin::{SkinError, SkinManifest, SkinRule};
use rekindle_types::dto::skin_tree::{NodeArt, SkinNode};

use super::{canonical, colours, parse_tokens, place, Files, Layout};
use crate::images::PngEncoding;
use crate::import::xfire_xml::total_chaos;
use crate::package::Package;
use crate::registry::{TokenEntry, ENTRIES};
use crate::{images, manifest, package};

/// Reuses the manifest and art checks while the builder changes only tokens.
#[derive(Default)]
pub(crate) struct WalkCheck {
    shared: Option<Shared>,
}

struct Shared {
    manifest: SkinManifest,
    files: Files,
    colour_files: BTreeSet<String>,
    projects_status_art: Option<bool>,
    art: Option<Result<TrialArt, SkinError>>,
}

pub(super) struct TrialArt {
    pub(super) images: Files,
    pub(super) layout: Layout,
}

impl WalkCheck {
    /// Check a candidate with the base walk's rules.
    pub(crate) fn trial(
        &mut self,
        bytes: &[u8],
        table: &[TokenEntry],
        skip: &dyn Fn(&SkinRule) -> bool,
    ) -> Result<(), SkinError> {
        let package = package::read(bytes)?;
        if self.shared.as_ref().is_some_and(|s| !s.matches(&package)) {
            self.shared = None;
        }
        let shared = match &mut self.shared {
            Some(shared) => shared,
            empty => empty.insert(Shared::new(&package)?),
        };
        let tokens = parse_tokens(&package, &shared.manifest)?;
        let art = shared
            .art
            .get_or_insert_with(|| TrialArt::check(&package, &shared.manifest))
            .as_ref()
            .map_err(Clone::clone)?;
        colours(
            &shared.manifest,
            &tokens,
            &art.layout.served,
            &art.images,
            table,
            skip,
        )
    }

    /// Check all rules and encode the canonical result.
    pub(crate) fn finish(self, bytes: &[u8]) -> Result<super::Canonical, SkinError> {
        let package = package::read(bytes)?;
        let (manifest, trial) = match self.shared.filter(|s| s.matches(&package)) {
            Some(shared) => (shared.manifest, shared.art.and_then(Result::ok)),
            None => (manifest::parse(&package)?, None),
        };
        canonical(&package, &manifest, ENTRIES, trial)
    }
}

impl Shared {
    fn new(package: &Package<'_>) -> Result<Self, SkinError> {
        let manifest = manifest::parse(package)?;
        let colour_files = colour_files(&manifest);
        let files = art_inputs(package, &colour_files)
            .map(|(name, bytes)| (name.to_owned(), bytes.to_vec()))
            .collect();
        let projects_status_art = total_chaos::projects_status_art(&manifest, package);
        Ok(Self {
            manifest,
            files,
            colour_files,
            projects_status_art,
            art: None,
        })
    }

    fn matches(&self, package: &Package<'_>) -> bool {
        // Manifest parsing also checks that every variant file exists.
        self.manifest
            .variants
            .iter()
            .all(|v| package.get(&v.tokens).is_some())
            && art_inputs(package, &self.colour_files).eq(self
                .files
                .iter()
                .map(|(name, bytes)| (name.as_str(), bytes.as_slice())))
            && self.projects_status_art == total_chaos::projects_status_art(&self.manifest, package)
    }
}

fn colour_files(manifest: &SkinManifest) -> BTreeSet<String> {
    let mut files = manifest.variants.iter().map(|v| v.tokens.clone()).collect();
    for layout in manifest.windows.values() {
        for tree in layout
            .tree
            .iter()
            .chain(layout.popups.values().map(|p| &p.tree))
        {
            keep_art_inputs(&tree.root, &mut files);
        }
    }
    files
}

/// Placement reads component art from the raw archive. A component can
/// name a variant file, so retain that entry among the art inputs.
fn keep_art_inputs(nodes: &[SkinNode], colour_files: &mut BTreeSet<String>) {
    for node in nodes {
        for image in node.art.iter().flat_map(NodeArt::images) {
            colour_files.remove(image);
        }
        keep_art_inputs(&node.children, colour_files);
    }
}

fn art_inputs<'a, 'bytes>(
    package: &'a Package<'bytes>,
    colour_files: &'a BTreeSet<String>,
) -> impl Iterator<Item = (&'a str, &'bytes [u8])> + 'a {
    package
        .files()
        .filter(|(name, _)| !colour_files.contains(*name))
}

impl TrialArt {
    fn check(package: &Package<'_>, manifest: &SkinManifest) -> Result<Self, SkinError> {
        let images = images::validate_with(package, manifest, PngEncoding::Trial)?;
        let layout = place(package, manifest)?;
        layout.check(&images)?;
        Ok(Self { images, layout })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn already_restored_total_chaos_uses_the_same_layout_with_different_archive_framing() {
        let raw = include_bytes!("../builtin/total-chaos.rkskin");
        let package = package::read(raw).unwrap();
        let mut reframed = raw.to_vec();
        let end = reframed.len();
        reframed[end - 2..].copy_from_slice(&1_u16.to_le_bytes());
        reframed.push(b'!');
        let reframed = package::read(&reframed).unwrap();
        let shared = Shared::new(&package).unwrap();
        assert!(shared.matches(&reframed));
    }

    #[test]
    fn a_token_file_used_as_component_art_stays_in_the_layout_inputs() {
        let raw = include_bytes!("../builtin/total-chaos.rkskin");
        let package = package::read(raw).unwrap();
        let mut manifest = manifest::parse(&package).unwrap();
        let name = manifest.variants[0].tokens.clone();
        assert!(colour_files(&manifest).contains(&name));
        let node = manifest
            .windows
            .values_mut()
            .find_map(|window| window.tree.as_mut())
            .and_then(|tree| tree.root.first_mut())
            .unwrap();
        node.art = Some(NodeArt::middle(name.clone(), 1, 1));
        assert!(!colour_files(&manifest).contains(&name));
    }
}
