use std::path::Path;

use super::{first_difference, SOURCES};

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

/// Every built-in imported from a legacy skin tree (its NOTICE says so) has
/// a recorded source, and every recorded source is a tree in the repository:
/// a pack the gate does not know is a pack it cannot keep current.
#[test]
fn every_imported_builtin_has_a_recorded_source() {
    let dir = root().join(super::BUILTIN_DIR);
    let mut imported: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| {
            let path = e.ok()?.path();
            let name = path
                .file_name()?
                .to_str()?
                .strip_suffix(".NOTICE")?
                .to_owned();
            let text = std::fs::read_to_string(&path).ok()?;
            text.lines()
                .next()?
                .contains("imported by `cargo xtask import-skin")
                .then_some(name)
        })
        .collect();
    imported.sort();
    let mut listed: Vec<String> = SOURCES.iter().map(|s| s.id.to_owned()).collect();
    listed.sort();
    assert_eq!(imported, listed);
    for s in SOURCES {
        assert!(
            root().join(s.from).is_dir(),
            "{}: no source tree {}",
            s.id,
            s.from
        );
    }
}

/// The first entry two packs differ in is named, by name order.
#[test]
fn the_first_differing_entry_is_named() {
    let dir = root().join(super::BUILTIN_DIR);
    let onyx = std::fs::read(dir.join("onyx.rkskin")).unwrap();
    let combat = std::fs::read(dir.join("combat.rkskin")).unwrap();
    assert_eq!(first_difference(&onyx, &onyx).unwrap(), None);
    let found = first_difference(&onyx, &combat).unwrap().unwrap();
    assert!(
        found.contains("only in") || found.ends_with("its bytes differ"),
        "{found}"
    );
}
