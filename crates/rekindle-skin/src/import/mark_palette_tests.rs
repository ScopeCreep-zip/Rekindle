//! The mark's colours by placement, over every built-in (item 12a): each
//! is stored in the pack, measured from the art the mark replaces, and
//! never the old fixed flame or a registry default.

use std::collections::{BTreeMap, BTreeSet};

use rekindle_types::dto::skin::{SkinManifest, TokenValue};

use super::mark_palette::{from_tokens, measure, MarkArt, Measured, Profile};
use crate::builtin::PACKS;
use crate::registry::mark::{self, PLACEMENTS, TONES};
use crate::registry::{entry_in, resolve, Base, ENTRIES};

/// The fixed flame the Host drew before item 12a (`BrandGlyphs.tsx`, the
/// `src/assets/brand/*.svg` sources): its gradient and highlight stops.
const OLD_FLAME: [[u8; 3]; 17] = [
    [0xff, 0x59, 0xc3],
    [0xff, 0x4e, 0xc0],
    [0xdc, 0x4d, 0xdc],
    [0x96, 0x58, 0xf0],
    [0x3e, 0x6c, 0xfd],
    [0x12, 0x70, 0xfd],
    [0x02, 0x56, 0xee],
    [0xb8, 0xe4, 0xff],
    [0x7f, 0xcd, 0xff],
    [0x38, 0xaa, 0xff],
    [0xff, 0xbf, 0xf0],
    [0xff, 0xd8, 0xf9],
    [0xff, 0xfd, 0xff],
    [0xe6, 0xf4, 0xff],
    [0xbf, 0xe5, 0xff],
    [0xcf, 0xea, 0xff],
    [0xff, 0xff, 0xff],
];

struct Pack {
    id: &'static str,
    manifest: SkinManifest,
    files: BTreeMap<String, Vec<u8>>,
    tokens: BTreeMap<String, TokenValue>,
    base: Base,
}

fn packs() -> Vec<Pack> {
    PACKS
        .iter()
        .map(|b| {
            let p = crate::package::read(b.bytes).unwrap();
            let manifest = crate::manifest::parse(&p).unwrap();
            let v = crate::serve::active(&manifest.variants).unwrap();
            let tokens = crate::tokens::parse(&v.tokens, p.get(&v.tokens).unwrap()).unwrap();
            let base = Base::of(v.base, v.contrast);
            Pack {
                id: b.id,
                files: crate::serve::files(&p),
                manifest,
                tokens,
                base,
            }
        })
        .collect()
}

fn rgb(v: &TokenValue) -> [u8; 3] {
    match v {
        TokenValue::Color { r, g, b, a: 255 } => [*r, *g, *b],
        other => panic!("a mark tone is an opaque colour, not {other:?}"),
    }
}

/// The pack's tokens without its mark tones: what the importer settled
/// before measuring.
fn settled(t: &BTreeMap<String, TokenValue>) -> BTreeMap<String, TokenValue> {
    t.iter()
        .filter(|(id, _)| !mark::is_mark(id))
        .map(|(id, v)| (id.clone(), v.clone()))
        .collect()
}

/// Every pixel colour of the images at `paths`.
fn pixels<'a>(
    paths: impl IntoIterator<Item = &'a String>,
    files: &BTreeMap<String, Vec<u8>>,
) -> BTreeSet<[u8; 3]> {
    let mut out = BTreeSet::new();
    for path in paths {
        for frame in crate::regions::frames(path, &files[path]).unwrap() {
            out.extend(
                frame
                    .pixels()
                    .filter(|p| p.0[3] > 0)
                    .map(|p| [p.0[0], p.0[1], p.0[2]]),
            );
        }
    }
    out
}

#[test]
fn every_builtin_stores_the_tones_its_logo_art_measures() {
    for pack in packs() {
        let want = measure(&pack.manifest, &pack.files)
            .unwrap()
            .tokens(&settled(&pack.tokens));
        assert_eq!(
            want.len(),
            PLACEMENTS.len() * TONES.len(),
            "builtin:{}",
            pack.id
        );
        for (id, v) in &want {
            assert_eq!(pack.tokens.get(id), Some(v), "builtin:{} {id}", pack.id);
        }
    }
}

/// Independent of how the tones are picked: every stored tone of every
/// built-in is a colour some pixel of the pack's mark art has (its own
/// placement's, else the pack's logo art), so no mark colour comes from
/// outside the pack.
#[test]
fn every_mark_tone_is_a_pixel_of_the_art_it_replaces() {
    for pack in packs() {
        let art = MarkArt::of(&pack.manifest, &pack.files);
        let logo: BTreeSet<String> = ["main", "chat", "popup", "title"]
            .iter()
            .filter_map(|p| art.images.get(p))
            .flatten()
            .cloned()
            .collect();
        assert!(!logo.is_empty(), "builtin:{} has no logo art", pack.id);
        for placement in PLACEMENTS {
            let paths = art.images.get(placement).unwrap_or(&logo);
            let shown = pixels(paths, &pack.files);
            for tone in TONES {
                let id = mark::id(placement, tone);
                let c = rgb(&pack.tokens[&id]);
                assert!(
                    shown.contains(&c),
                    "builtin:{} {id} {c:02x?} is no pixel of {paths:?}",
                    pack.id
                );
            }
        }
    }
}

#[test]
fn no_builtin_mark_takes_the_old_flame_or_a_registry_default() {
    for pack in packs() {
        let resolved = resolve(ENTRIES, pack.base, &pack.tokens);
        let art = MarkArt::of(&pack.manifest, &pack.files);
        let every = pixels(art.images.values().flatten(), &pack.files);
        for e in mark::MARK {
            // Explicit in the pack: never the row's default or derivation.
            assert!(
                pack.tokens.contains_key(e.id),
                "builtin:{} lacks {}",
                pack.id,
                e.id
            );
            let served = resolved.iter().find(|(r, _)| r.id == e.id).unwrap();
            let c = rgb(&served.1);
            assert_eq!(Some(&served.1), pack.tokens.get(e.id));
            let default = rgb(&e.defaults.on(pack.base).value());
            assert_ne!(c, default, "builtin:{} {} is its default", pack.id, e.id);
            // The old flame's colours only where the pack's own art has
            // them (Symbiosis's white X is white).
            assert!(
                !OLD_FLAME.contains(&c) || every.contains(&c),
                "builtin:{} {} is the old flame's {c:02x?}",
                pack.id,
                e.id
            );
        }
    }
}

/// The mutation case: recolouring the art one placement alone replaces
/// moves that placement's tones, and no other placement with art of its
/// own; over every built-in and every such placement.
#[test]
fn recolouring_one_placements_art_moves_only_its_tones() {
    let mut moved = 0;
    for pack in packs() {
        let art = MarkArt::of(&pack.manifest, &pack.files);
        let before = art.measure(&pack.files).unwrap();
        for (placement, paths) in &art.images {
            let others: Vec<&String> = art
                .images
                .iter()
                .filter(|(p, _)| p != &placement)
                .flat_map(|(_, s)| s)
                .collect();
            let shared = |path: &String| {
                others
                    .iter()
                    .any(|o| *o == path || pack.files[*o] == pack.files[path])
            };
            if paths.iter().any(shared) {
                continue;
            }
            let mut files = pack.files.clone();
            for path in paths {
                let changed = recoloured(path, &files[path]);
                files.insert(path.clone(), changed);
            }
            let after: Measured = art.measure(&files).unwrap();
            assert_ne!(
                before.by_placement[placement], after.by_placement[placement],
                "builtin:{} {placement}",
                pack.id
            );
            for (other, profile) in &before.by_placement {
                if other != placement {
                    assert_eq!(
                        &after.by_placement[other], profile,
                        "builtin:{} {other} moved with {placement}",
                        pack.id
                    );
                }
            }
            moved += 1;
        }
    }
    assert!(moved > 0, "no placement's art stands alone in any built-in");
}

/// `bytes` (a PNG) with every pixel's channels rotated and inverted: a
/// different colour everywhere, alpha kept.
fn recoloured(path: &str, bytes: &[u8]) -> Vec<u8> {
    let mut image = crate::regions::frames(path, bytes)
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    for p in image.pixels_mut() {
        let [r, g, b, a] = p.0;
        p.0 = [255 - b, 255 - r, g ^ 0x5a, a];
    }
    rekindle_image::encode_png(&rekindle_image::DynamicImage::ImageRgba8(image)).unwrap()
}

fn colour(hex: u32) -> TokenValue {
    let [_, r, g, b] = hex.to_be_bytes();
    TokenValue::Color { r, g, b, a: 255 }
}

/// A pack with no logo art takes its own colours, never the registry's:
/// the flame its accent text into its ground, the core and word its text.
#[test]
fn a_pack_with_no_logo_art_takes_its_own_settled_colours() {
    let tokens = BTreeMap::from([
        ("accent.text".to_owned(), colour(0x00c0_4020)),
        ("text.primary".to_owned(), colour(0x00f0_e0d0)),
        ("bg.primary".to_owned(), colour(0x0010_1010)),
    ]);
    let none = Measured {
        by_placement: BTreeMap::new(),
        logo: None,
    };
    let out = none.tokens(&tokens);
    let p = from_tokens(&tokens).unwrap();
    assert_eq!(p.start, [0xc0, 0x40, 0x20]);
    assert_eq!(
        (p.highlight, p.word),
        ([0xf0, 0xe0, 0xd0], [0xf0, 0xe0, 0xd0])
    );
    for c in [p.mid, p.end, p.shadow] {
        assert!(
            c[0] < 0xc0 && c[0] > 0x10,
            "{c:02x?} runs from accent to ground"
        );
    }
    assert_eq!(out.len(), PLACEMENTS.len() * TONES.len());
    assert_eq!(out["mark.title.start"], colour(0x00c0_4020));
    // Text alone serves both; nothing at all serves no mark (the
    // registry's rows then follow the package's text, never its defaults).
    let text_only = BTreeMap::from([("text.base".to_owned(), colour(0x0080_8080))]);
    assert_eq!(
        from_tokens(&text_only).map(|p| p.start),
        Some([0x80, 0x80, 0x80])
    );
    assert!(none.tokens(&BTreeMap::new()).is_empty());
    for e in mark::MARK {
        let d = entry_in(ENTRIES, e.id).unwrap().derivation.unwrap();
        assert!(
            d.sources()
                .iter()
                .all(|s| ["accent.text", "text.primary"].contains(s)),
            "{}",
            e.id
        );
    }
}

/// A placement with no art of its own takes the pack's logo palette.
#[test]
fn a_placement_with_no_art_takes_the_pack_logo_palette() {
    let logo = Profile {
        start: [1, 2, 3],
        mid: [4, 5, 6],
        end: [7, 8, 9],
        highlight: [10, 11, 12],
        shadow: [13, 14, 15],
        word: [16, 17, 18],
    };
    let m = Measured {
        by_placement: BTreeMap::from([("main", logo)]),
        logo: Some(Profile {
            word: [99, 99, 99],
            ..logo
        }),
    };
    let out = m.tokens(&BTreeMap::new());
    assert_eq!(out["mark.main.word"], colour(0x0010_1112));
    assert_eq!(out["mark.popup.word"], colour(0x0063_6363));
}

/// Prints each built-in's measured tones (`--nocapture`), for review.
#[test]
fn print_the_builtin_tones() {
    for pack in packs() {
        let m = measure(&pack.manifest, &pack.files).unwrap();
        let art = MarkArt::of(&pack.manifest, &pack.files);
        println!("{}", pack.id);
        for (placement, p) in &m.by_placement {
            let hex: Vec<String> = p
                .tones()
                .iter()
                .map(|[r, g, b]| format!("#{r:02x}{g:02x}{b:02x}"))
                .collect();
            println!(
                "  {placement:6} {} {:?}",
                hex.join(" "),
                art.images[placement]
            );
        }
    }
}
