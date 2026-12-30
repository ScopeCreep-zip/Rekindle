use crate::tokens::{names, Depth, Glyphs, Theme};
use crate::words::asking as words;

#[test]
fn a_theme_that_misses_nothing_says_nothing_and_one_that_misses_says_how_many() {
    assert_eq!(words::theme_misses(&[]), None);
    let one = ["body on well is 4.38:1, and text asks 4.50:1".to_owned()];
    let said = words::theme_misses(&one).expect("it misses one");
    assert!(
        said.starts_with("1 contrast exception: body on well"),
        "{said}"
    );
    let two = [one[0].clone(), "line on ground is 2.10:1".to_owned()];
    let said = words::theme_misses(&two).expect("it misses two");
    assert!(said.starts_with("2 contrast exceptions"), "{said}");
    assert!(said.contains("body on well"), "the first is said: {said}");
}

/// Every theme offered can be shown: the selection lists none it would
/// then refuse.
#[test]
fn every_theme_offered_loads() {
    for name in names() {
        let loaded = Theme::load(name, Depth::TrueColour, Glyphs::UNICODE);
        assert!(loaded.is_ok(), "{name}: {:?}", loaded.err());
    }
    assert!(names().len() > 40, "ours and opaline's: {}", names().len());
}
