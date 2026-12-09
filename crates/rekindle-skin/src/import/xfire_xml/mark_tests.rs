//! Xfire Classic's mark follows its theme (item 12a): the pack tints its
//! logo by the theme's signed `LogoCG` shift (`xfirethemes.xml:39`, Orange
//! Peel's at `:556`), the importer bakes the shift into the pixels it
//! measures, so the mark's tones move with the theme the import reads.

use std::path::Path;

use super::*;
use crate::import::mark_palette::{self, Profile};

const THEMES: &str = "xfirethemes.xml";
/// The default theme's logo shift, as the source writes it.
const BLUE: &str = r#"<Color name="LogoCG"				red="-34"	green="-11"	blue="57"	alpha="0" />"#;
/// Orange Peel's logo shift (`xfirethemes.xml:556`).
const ORANGE: &str = r#"<Color name="LogoCG"				red="60"	green="0"	blue="-80"	alpha="0" />"#;

/// The Classic source tree (`legacy/skins/xfire-classic/xfire`).
fn classic() -> Tree {
    fn walk(root: &Path, dir: &Path, out: &mut Tree) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                let name = path.strip_prefix(root).unwrap().to_string_lossy();
                out.insert(name.replace('\\', "/"), std::fs::read(&path).unwrap());
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../legacy/skins/xfire-classic/xfire");
    let mut tree = Tree::new();
    walk(&root, &root, &mut tree);
    tree
}

/// Each placement's measured tones of `tree`, built as [`import`] builds it.
fn marks(tree: &Tree) -> BTreeMap<&'static str, Profile> {
    let read = read(tree).unwrap();
    let (skin_base, _) = base_of(&read.tokens);
    let m = manifest(
        "xfire-classic",
        &read,
        (&tree_hash(tree), tree),
        skin_base,
        (read.authorship(None), None),
    );
    mark_palette::measure(&m, &art_files(&read).unwrap())
        .unwrap()
        .by_placement
}

/// How far `c` leans blue over red.
fn blue_over_red([r, _, b]: [u8; 3]) -> i32 {
    i32::from(b) - i32::from(r)
}

#[test]
fn classics_mark_follows_its_theme_logo_shift() {
    let blue = classic();
    let themes = String::from_utf8(blue[THEMES].clone()).unwrap();
    assert_eq!(themes.matches(BLUE).count(), 2, "the default and Blues");
    let mut orange = blue.clone();
    orange.insert(
        THEMES.to_owned(),
        themes.replacen(BLUE, ORANGE, 1).into_bytes(),
    );
    let (blue, orange) = (marks(&blue), marks(&orange));
    for placement in ["main", "title"] {
        let (b, o) = (blue[placement], orange[placement]);
        // The tinted word and flame lean blue under the default theme and
        // red under Orange Peel (#2a4185 and #884c00 from #4c4c4c).
        for (tone, (b, o)) in ["start", "word"]
            .into_iter()
            .zip([(b.start, o.start), (b.word, o.word)])
        {
            assert!(blue_over_red(b) > 0, "{placement}.{tone} {b:02x?}");
            assert!(blue_over_red(o) < 0, "{placement}.{tone} {o:02x?}");
        }
    }
    // The shipped Classic is the default theme's.
    let shipped = crate::builtin::PACKS
        .iter()
        .find(|p| p.id == "xfire-classic")
        .unwrap();
    let package = crate::package::read(shipped.bytes).unwrap();
    let stored = crate::tokens::parse("tokens.json", package.get("tokens.json").unwrap()).unwrap();
    let [r, g, b] = blue["main"].word;
    assert_eq!(
        stored.get("mark.main.word"),
        Some(&TokenValue::Color { r, g, b, a: 255 })
    );
}
