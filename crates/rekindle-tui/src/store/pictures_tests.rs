use rekindle_image::ImageKind;

use super::{Pictures, Standing, Want, MOST_PICTURES};

fn want(attachment: &str) -> Want {
    Want {
        community: "c".into(),
        channel: "general".into(),
        attachment: attachment.into(),
        kind: ImageKind::Png,
        room: 40,
    }
}

#[test]
fn a_picture_is_asked_for_once_however_often_it_is_drawn_without() {
    let mut pictures = Pictures::default();
    assert_eq!(pictures.of(want("a")), Standing::Awaited);
    assert_eq!(pictures.of(want("a")), Standing::Awaited);
    assert_eq!(pictures.take_wanted(), [want("a")]);
    assert_eq!(pictures.of(want("a")), Standing::Awaited);
    assert!(pictures.take_wanted().is_empty(), "it is on its way");
}

#[test]
fn one_that_is_refused_says_why_and_is_not_asked_for_again() {
    let mut pictures = Pictures::default();
    pictures.of(want("a"));
    pictures.take_wanted();
    pictures.arrived("a", Err("too large".to_owned()));
    assert_eq!(pictures.of(want("a")), Standing::Refused("too large"));
    assert_eq!(pictures.take_wanted(), [], "a refusal is an answer");
}

#[test]
fn the_oldest_gives_way_and_is_asked_for_again_when_it_is_drawn() {
    let mut pictures = Pictures::default();
    for nth in 0..=MOST_PICTURES {
        pictures.arrived(&format!("p{nth}"), Err("no".to_owned()));
    }
    assert_eq!(pictures.len(), MOST_PICTURES);
    assert_eq!(pictures.of(want("p0")), Standing::Awaited);
    assert_eq!(pictures.take_wanted(), [want("p0")]);
    assert_eq!(
        pictures.of(want("p1")),
        Standing::Awaited,
        "p1 gave way to p0"
    );
    assert_eq!(pictures.len(), MOST_PICTURES);
}
