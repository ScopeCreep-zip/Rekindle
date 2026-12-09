//! The Rekindle mark's colours, measured from the art it replaces (owner
//! 2026-12-03, item 12a: "the logo and colors need to mesh with the skin
//! just like they did with xfire"; `registry::mark`). Xfire's logo was
//! drawn in each pack's own treatment (Symbiosis's white X on its metal
//! plate, XGlow's cyan wordmark, Classic's grey word tinted by the theme's
//! shift), so the flame that stands in for it takes that treatment.
//!
//! The importer measures the pack's built files (the decoded, colour-keyed
//! and tinted pixels it is about to archive) and writes six tones per
//! placement into the variant's tokens:
//!
//! - **What a placement replaces.** `main` and `chat` are the art of every
//!   node the brand pass covers (`skin_tree::brand`: a logo or Xfire decor,
//!   or a node painting the same image) in the buddy list and in the
//!   conversation and Community windows, with what lies under such a node;
//!   `popup` the same in the popups; `title` the title strips' logo images;
//!   `menu` the art of the renamed menu titles (the File menu the Host
//!   calls "Rekindle", where it draws the mark on XGlow's `FileMenu`).
//!   Each image counts once, by content, in path order.
//! - **The ink.** In each image the pixels that stand off their row's
//!   ground (`skin_tree::cover`'s rule: a row's ground is the commonest
//!   colour of its outer quarters, a pixel differs when a channel is more
//!   than 24 from it), so an opaque plate is left out (Symbiosis's metal,
//!   Combat's gunmetal) and a colour-keyed logo is all ink (Classic's
//!   word). An image with no such pixel (a flat plate) is all ink.
//! - **The tones.** The ink pixels, by luma (Rec. 709 weights on the
//!   encoded channels) then red, green and blue: `shadow` the darkest,
//!   `end`, `mid` and `start` the quartiles, `highlight` the brightest (the
//!   core, as `skin_tree::label_style` takes a word's brightest pixel).
//!   `word` is the commonest colour of the lit half of the ink (at or
//!   above its median) of the placement's widest image, the wordmark's
//!   letters, a tie to the brighter: XGlow's cyan letters, not their dark
//!   reflection below. Every tone is a pixel of the art; flat art gives a
//!   flat mark.
//! - **A placement with no art** takes the pack's logo palette (every
//!   `main`, `chat`, `popup` and `title` image pooled); a pack with no logo
//!   art takes its own settled colours ([`from_tokens`]), never the
//!   registry's.
//!
//! Classic's logo is tinted by its theme's signed shift
//! (`xfire_xml::bitmap::shift`), and the shift is baked into the pixels
//! measured here, so the mark follows the theme the import reads.

use std::collections::{BTreeMap, BTreeSet};

use rekindle_types::dto::skin::{SkinError, SkinManifest, SkinWindow, TokenValue};
use rekindle_types::dto::skin_title::TitleRole;
use rekindle_types::dto::skin_tree::{NodeRole, SkinNode};

use crate::colour;
use crate::package::Package;
use crate::registry::mark::{self, PLACEMENTS};
use crate::skin_tree::brand::Marks;
use crate::skin_tree::cover::{differing, seen};
use crate::skin_tree::titles::menu_of;

/// The placements whose art is Xfire's logo (pooled as the pack's logo
/// palette); `menu` is a menu title's.
const LOGO_PLACEMENTS: [&str; 4] = ["main", "chat", "popup", "title"];

/// One placement's tones, sRGB, in [`mark::TONES`] order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Profile {
    pub start: [u8; 3],
    pub mid: [u8; 3],
    pub end: [u8; 3],
    pub highlight: [u8; 3],
    pub shadow: [u8; 3],
    pub word: [u8; 3],
}

impl Profile {
    /// The tones in [`mark::TONES`] order.
    #[must_use]
    pub fn tones(&self) -> [[u8; 3]; 6] {
        [
            self.start,
            self.mid,
            self.end,
            self.highlight,
            self.shadow,
            self.word,
        ]
    }
}

/// The images each placement's marks replace, by path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MarkArt {
    pub images: BTreeMap<&'static str, BTreeSet<String>>,
}

impl MarkArt {
    /// The art of a pack's marks, found in its built `manifest`.
    #[must_use]
    pub fn of(manifest: &SkinManifest, files: &BTreeMap<String, Vec<u8>>) -> Self {
        let package = Package::of_files(files);
        let marks = Marks::of(manifest.windows.values(), &package);
        let mut art = Self::default();
        for (window, layout) in &manifest.windows {
            let placement = match window {
                SkinWindow::Main => "main",
                SkinWindow::Chat | SkinWindow::Community => "chat",
            };
            if let Some(tree) = &layout.tree {
                art.logos(placement, &tree.root, false, &marks);
                art.menus(&tree.root);
            }
            for popup in layout.popups.values() {
                art.logos("popup", &popup.tree.root, false, &marks);
                art.menus(&popup.tree.root);
            }
            let title_logos = layout
                .title
                .iter()
                .flat_map(|t| &t.parts)
                .filter(|p| p.role == TitleRole::Logo)
                .filter_map(|p| p.image.clone());
            art.images.entry("title").or_default().extend(title_logos);
        }
        art.images.retain(|_, paths| !paths.is_empty());
        art
    }

    fn add(&mut self, placement: &'static str, n: &SkinNode) {
        let normal = n.art.iter().flat_map(|a| a.normal.values());
        self.images
            .entry(placement)
            .or_default()
            .extend(normal.map(|p| p.image.clone()));
    }

    /// Every node the brand pass covers under `nodes`, and what lies under
    /// it (`inside` a covered ancestor).
    fn logos(&mut self, placement: &'static str, nodes: &[SkinNode], inside: bool, m: &Marks<'_>) {
        for n in nodes {
            let mine = m.shown_by(n);
            if mine || inside {
                self.add(placement, n);
            }
            self.logos(placement, &n.children, inside || mine, m);
        }
    }

    /// Every renamed menu title under `nodes`, with its parts.
    fn menus(&mut self, nodes: &[SkinNode]) {
        fn all(art: &mut MarkArt, n: &SkinNode) {
            art.add("menu", n);
            for c in &n.children {
                all(art, c);
            }
        }
        for n in nodes {
            if n.role == NodeRole::MenuTitle && menu_of(n).is_some_and(|m| m.title().renamed()) {
                all(self, n);
            } else {
                self.menus(&n.children);
            }
        }
    }

    /// Each placement's measured tones; a placement with no art is absent.
    ///
    /// # Errors
    /// An image the manifest names missing from `files` or not decoding.
    pub fn measure(&self, files: &BTreeMap<String, Vec<u8>>) -> Result<Measured, SkinError> {
        let mut by_placement = BTreeMap::new();
        for (placement, paths) in &self.images {
            if let Some(p) = profile(paths, files)? {
                by_placement.insert(*placement, p);
            }
        }
        let pooled: BTreeSet<String> = LOGO_PLACEMENTS
            .iter()
            .filter_map(|p| self.images.get(p))
            .flatten()
            .cloned()
            .collect();
        Ok(Measured {
            by_placement,
            logo: profile(&pooled, files)?,
        })
    }
}

/// The tones measured from a pack's art.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Measured {
    pub by_placement: BTreeMap<&'static str, Profile>,
    /// Every logo placement's art pooled: what a placement with no art of
    /// its own takes.
    pub logo: Option<Profile>,
}

impl Measured {
    pub(super) fn token_file(
        &self,
        settled: &BTreeMap<String, TokenValue>,
    ) -> Result<Vec<u8>, SkinError> {
        let mut merged = settled.clone();
        merged.extend(self.tokens(settled));
        crate::output::token_file(crate::draft::TOKENS, &merged)
    }

    /// The mark tokens of every placement: its own art's tones, else the
    /// pack's logo palette, else [`from_tokens`] of the pack's `settled`
    /// colours; none when the pack has no art and no text colour.
    #[must_use]
    pub fn tokens(&self, settled: &BTreeMap<String, TokenValue>) -> BTreeMap<String, TokenValue> {
        let fallback = self.logo.or_else(|| from_tokens(settled));
        let mut out = BTreeMap::new();
        for placement in PLACEMENTS {
            let Some(p) = self.by_placement.get(placement).copied().or(fallback) else {
                continue;
            };
            for (tone, [r, g, b]) in mark::TONES.iter().zip(p.tones()) {
                out.insert(
                    mark::id(placement, tone),
                    TokenValue::Color { r, g, b, a: 255 },
                );
            }
        }
        out
    }
}

/// The tones of the art of a pack's marks, from its built `manifest` and
/// `files` (the importer's, before its token file is written).
///
/// # Errors
/// What [`MarkArt::measure`] refuses.
pub fn measure(
    manifest: &SkinManifest,
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<Measured, SkinError> {
    MarkArt::of(manifest, files).measure(files)
}

/// Rec. 709 luma of encoded sRGB, in ten-thousandths.
fn luma([r, g, b]: [u8; 3]) -> u32 {
    2126 * u32::from(r) + 7152 * u32::from(g) + 722 * u32::from(b)
}

/// The ink of `image` (see the module doc).
fn ink(image: &rekindle_image::RgbaImage) -> Vec<[u8; 3]> {
    let differs = differing(image);
    let pixels: Vec<[u8; 4]> = image.rows().flatten().map(|p| seen(p.0)).collect();
    let rgb = |p: &[u8; 4]| [p[0], p[1], p[2]];
    let standing: Vec<[u8; 3]> = pixels
        .iter()
        .zip(&differs)
        .filter(|(p, d)| **d && p[3] == 255)
        .map(|(p, _)| rgb(p))
        .collect();
    if !standing.is_empty() {
        return standing;
    }
    let opaque: Vec<[u8; 3]> = pixels.iter().filter(|p| p[3] == 255).map(rgb).collect();
    if !opaque.is_empty() {
        return opaque;
    }
    pixels.iter().filter(|p| p[3] > 0).map(rgb).collect()
}

/// The tones of the images at `paths` (see the module doc); `None` when
/// they hold no ink.
fn profile(
    paths: &BTreeSet<String>,
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<Option<Profile>, SkinError> {
    let mut seen_digests = BTreeSet::new();
    let mut all: Vec<[u8; 3]> = Vec::new();
    let mut widest: Option<(u32, Vec<[u8; 3]>)> = None;
    for path in paths {
        let bytes = files.get(path).ok_or_else(|| {
            SkinError::new(
                path.as_str(),
                rekindle_types::dto::skin::SkinRule::MissingEntry {
                    field: "the mark's art".to_owned(),
                },
            )
        })?;
        if !seen_digests.insert(*blake3::hash(bytes).as_bytes()) {
            continue;
        }
        let Some(image) = crate::regions::frames(path, bytes)?.into_iter().next() else {
            continue;
        };
        let own = ink(&image);
        if own.is_empty() {
            continue;
        }
        if widest.as_ref().is_none_or(|(w, _)| image.width() > *w) {
            widest = Some((image.width(), own.clone()));
        }
        all.extend(own);
    }
    let Some((_, mut word_ink)) = widest else {
        return Ok(None);
    };
    word_ink.sort_by_key(|c| (luma(*c), *c));
    all.sort_by_key(|c| (luma(*c), *c));
    let at = |quarter: usize| all[(all.len() - 1) * quarter / 4];
    Ok(Some(Profile {
        start: at(3),
        mid: at(2),
        end: at(1),
        highlight: at(4),
        shadow: at(0),
        word: commonest(&word_ink[word_ink.len() / 2..]),
    }))
}

/// The commonest colour of `ink`, a tie to the brighter.
fn commonest(ink: &[[u8; 3]]) -> [u8; 3] {
    let mut counts: BTreeMap<[u8; 3], usize> = BTreeMap::new();
    for c in ink {
        *counts.entry(*c).or_default() += 1;
    }
    counts
        .into_iter()
        .max_by_key(|&(c, n)| (n, luma(c), c))
        .map_or([0; 3], |(c, _)| c)
}

/// The first of `ids` the pack sets, composited over `under`.
fn first(t: &BTreeMap<String, TokenValue>, ids: &[&str], under: [u8; 3]) -> Option<[u8; 3]> {
    ids.iter().find_map(|id| match t.get(*id) {
        Some(TokenValue::Color { r, g, b, a }) => Some(colour::over([*r, *g, *b, *a], under)),
        _ => None,
    })
}

/// The mark of a pack with no logo art, from its own settled colours: the
/// flame its accent text (else its link, else its text) run down into its
/// window ground (`bg.primary`, else the nearest ground it sets, else the
/// accent's own dark), the core and the word its text (else its accent).
/// `None` when the pack sets no text colour at all.
#[must_use]
pub fn from_tokens(t: &BTreeMap<String, TokenValue>) -> Option<Profile> {
    let ground_of = first(
        t,
        &[
            "bg.primary",
            "bg.dark",
            "bg.base",
            "bg.panel",
            "bg.secondary",
        ],
        [0, 0, 0],
    );
    let under = ground_of.unwrap_or([0, 0, 0]);
    let accent = first(
        t,
        &["accent.text", "link", "text.primary", "text.base"],
        under,
    )?;
    let text = first(
        t,
        &["text.primary", "text.base", "accent.text", "link"],
        under,
    )?;
    let opaque = |[r, g, b]: [u8; 3]| [r, g, b, 255];
    let ground = ground_of.unwrap_or_else(|| {
        let [r, g, b, _] = colour::mix([0, 0, 0, 255], opaque(accent), 750);
        [r, g, b]
    });
    let toward = |weight: u16| {
        let [r, g, b, _] = colour::mix(opaque(accent), opaque(ground), weight);
        [r, g, b]
    };
    Some(Profile {
        start: accent,
        mid: toward(700),
        end: toward(450),
        highlight: text,
        shadow: toward(200),
        word: text,
    })
}
