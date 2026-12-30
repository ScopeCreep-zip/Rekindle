use rekindle_image::{encode_png, DynamicImage, ImageKind, Rgba, RgbaImage};

use super::{cells_for, kind_of_type, Picture, MOST_ROWS};

const RED: [u8; 4] = [200, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 200, 255];
const GROUND: [u8; 3] = [10, 20, 30];

/// A PNG `width` by `height` whose upper half is one colour and whose
/// lower half another.
fn png(width: u32, height: u32, upper: [u8; 4], lower: [u8; 4]) -> Vec<u8> {
    let image = RgbaImage::from_fn(width, height, |_, y| {
        Rgba(if y < height / 2 { upper } else { lower })
    });
    encode_png(&DynamicImage::ImageRgba8(image)).expect("a PNG")
}

#[test]
fn a_picture_keeps_its_shape_in_the_room_it_has() {
    // A cell is two pixels tall: a square picture is twice as wide in
    // cells as it is tall, and is made narrower to fit the rows it may take.
    assert_eq!(cells_for((20, 20), 80), (20, 10));
    assert_eq!(cells_for((40, 40), 80), (32, MOST_ROWS));
    assert_eq!(cells_for((400, 100), 40), (40, 5));
    // Too tall for the rows it may take: narrower, never cut.
    let (columns, rows) = cells_for((100, 1000), 80);
    assert!(rows <= MOST_ROWS && rows + 1 >= MOST_ROWS, "{rows} rows");
    assert!(columns <= 4, "{columns} columns for a tenth of its height");
    // Never larger than it is, and never nothing.
    assert_eq!(cells_for((3, 2), 80), (3, 1));
    assert_eq!(cells_for((0, 0), 80), (1, 1));
    assert_eq!(cells_for((5000, 5), 0), (1, 1));
}

#[test]
fn each_cell_shows_the_pixel_above_and_the_pixel_below() {
    let bytes = png(8, 8, RED, BLUE);
    let picture = Picture::decode(&bytes, ImageKind::Png, 80, GROUND).expect("it decodes");
    assert_eq!(picture.cells(), (8, 4));
    let red = [200, 0, 0];
    let blue = [0, 0, 200];
    assert!(picture.row(0).all(|cell| cell == (red, red)));
    assert!(picture.row(3).all(|cell| cell == (blue, blue)));
    assert_eq!(picture.row(0).count(), 8);
    assert_eq!(picture.row(4).count(), 0, "there is no fifth row");
}

#[test]
fn a_larger_picture_is_averaged_down_and_what_is_clear_shows_the_ground() {
    let bytes = png(160, 80, RED, [0, 0, 0, 0]);
    let picture = Picture::decode(&bytes, ImageKind::Png, 20, GROUND).expect("it decodes");
    assert_eq!(picture.cells(), (20, 5));
    assert_eq!(picture.row(0).next(), Some(([200, 0, 0], [200, 0, 0])));
    assert_eq!(picture.row(4).next(), Some((GROUND, GROUND)));
}

#[test]
fn only_the_kind_declared_is_decoded() {
    let bytes = png(4, 4, RED, BLUE);
    assert!(Picture::decode(&bytes, ImageKind::Jpeg, 80, GROUND).is_err());
    assert!(Picture::decode(b"not a picture", ImageKind::Png, 80, GROUND).is_err());
    assert_eq!(kind_of_type("image/png"), Some(ImageKind::Png));
    assert_eq!(kind_of_type("image/svg+xml"), None);
    assert_eq!(kind_of_type("text/html"), None);
}

#[test]
fn a_picture_says_its_size_and_none_of_its_pixels() {
    let bytes = png(4, 4, RED, BLUE);
    let picture = Picture::decode(&bytes, ImageKind::Png, 80, GROUND).expect("it decodes");
    let printed = format!("{picture:?}");
    assert!(printed.contains("columns: 4"), "{printed}");
    assert!(!printed.contains("200"), "{printed}");
}
