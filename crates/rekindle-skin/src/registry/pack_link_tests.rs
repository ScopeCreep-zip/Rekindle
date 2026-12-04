use super::*;

/// A greyscale pack's link is its text toward its ground, at 4.5:1 there,
/// never the text itself.
#[test]
fn a_hueless_pack_takes_its_text_toward_its_ground() {
    let (black, grey, white) = ([0, 0, 0], [0xc9, 0xc9, 0xc9], [255, 255, 255]);
    let link = toward_ground(black, grey);
    assert_ne!(link, black);
    assert!(colour::contrast(link, grey) >= 4.5);
    assert!(colour::contrast(link, grey) < 4.7, "{link:?}");
    let on_black = toward_ground(white, black);
    assert!(colour::contrast(on_black, white) >= 3.0, "{on_black:?}");
}

/// A pack with a chromatic colour apart from its text links in it; one
/// whose accent text is nearly its body text skips it.
#[test]
fn a_pack_links_in_its_own_hue_apart_from_its_text() {
    let mut t = BTreeMap::new();
    let c = |r, g, b| TokenValue::Color { r, g, b, a: 255 };
    t.insert("accent.text".to_owned(), c(0xd1, 0xf0, 0xf6));
    t.insert("text.status".to_owned(), c(0x74, 0xe2, 0xf8));
    let link = derive(&t, [0x0a, 0x0a, 0x0a], [0xfa, 0xfa, 0xf9], |_| true);
    assert_eq!(link, [0x74, 0xe2, 0xf8]);
}

#[test]
fn a_walk_step_may_not_bring_the_link_within_reach_of_the_text() {
    let text = [0x89, 0xf7, 0xff];
    // XGlow's derived link walked toward its cyan text.
    assert!(!step_keeps_apart(
        [0x2c, 0x98, 0xac],
        [0x4d, 0xc0, 0xc6],
        text
    ));
    assert!(step_keeps_apart(
        [0x2c, 0x98, 0xac],
        [0x26, 0x8c, 0x9f],
        text
    ));
    // An authored pair already that close may move without closing further.
    assert!(step_keeps_apart(text, text, text));
}
