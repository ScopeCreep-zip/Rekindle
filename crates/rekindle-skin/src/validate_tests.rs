use super::*;

const TOTAL_CHAOS: &[u8] = include_bytes!("../builtin/total-chaos.rkskin");

#[test]
fn an_import_trial_accepts_the_pixels_that_the_final_pack_keeps() {
    let mut walk = WalkCheck::default();
    walk.trial(TOTAL_CHAOS, ENTRIES, &|_| false).unwrap();
    assert_eq!(walk.finish(TOTAL_CHAOS).unwrap().bytes, TOTAL_CHAOS);
    assert_eq!(run(TOTAL_CHAOS).unwrap().bytes, TOTAL_CHAOS);
}

#[test]
fn a_trial_rechecks_changed_art_and_refuses_the_same_bad_png_as_final_validation() {
    let mut walk = WalkCheck::default();
    walk.trial(TOTAL_CHAOS, ENTRIES, &|_| false).unwrap();
    let source = package::read(TOTAL_CHAOS).unwrap();
    let mut files: BTreeMap<String, Vec<u8>> = source
        .files()
        .map(|(name, bytes)| (name.to_owned(), bytes.to_vec()))
        .collect();
    let (name, png) = files
        .iter_mut()
        .find(|(name, _)| {
            name.starts_with("assets/")
                && std::path::Path::new(name)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
        })
        .unwrap();
    let name = name.clone();
    png.truncate(8);
    let broken = output::zip(&files).unwrap();
    let refusal = run(&broken).unwrap_err();
    assert_eq!(refusal.entry, name);
    assert_eq!(walk.trial(&broken, ENTRIES, &|_| false), Err(refusal));
}
