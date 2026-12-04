use super::*;

/// An ink 1.3:1 on its ground moves until it reads 4.5:1 on every row,
/// keeping its hue; one that reads stays.
#[test]
fn an_unreadable_ink_moves_to_the_floor_on_every_row() {
    let grounds = [[0x2d, 0x2d, 0x2d], [0x3a, 0x3a, 0x3a]];
    let dim = [0x4a, 0x55, 0x3c];
    assert!(worst(dim, &grounds) < 1.5);
    let read = readable(dim, &grounds, floor(true, 12));
    assert!(worst(read, &grounds) >= 4.5, "{read:?}");
    let [_, a0, b0] = lightness::oklab(dim);
    let [_, a, b] = lightness::oklab(read);
    assert!((a - a0).abs() < 0.02 && (b - b0).abs() < 0.02);
    assert_eq!(readable([255, 255, 255], &grounds, 4.5), [255, 255, 255]);
}

#[test]
fn a_glyph_and_large_text_take_three_to_one() {
    assert!((floor(false, 10) - 3.0).abs() < f64::EPSILON);
    assert!((floor(true, 24) - 3.0).abs() < f64::EPSILON);
    assert!((floor(true, 13) - 4.5).abs() < f64::EPSILON);
}
