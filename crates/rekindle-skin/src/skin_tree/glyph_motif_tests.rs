//! The Communities glyph draws no person or people (item 12c; owner and
//! lead 2026-12-03): Friends draws them on every built-in strip, so a
//! figure in the community mark repeats Friends whatever its outline. The
//! rule is read off the drawing's data, not recognised in pixels, and the
//! drawing is checked legible at 1x and 2x.
//!
//! **The motif rule.** No primitive of `communities-glyph.json` is named
//! or shaped as a figure:
//!
//! - **named**: the file holds only its view box and its `ink` and `shade`
//!   layers of bare point lists, and no word of [`FIGURE_WORDS`] anywhere;
//! - **no head**: no primitive is a disc, a polygon of eight or more
//!   corners whose isoperimetric quotient `4 pi A / P^2` is 0.8 or more (a
//!   regular octagon's is 0.95, a square's 0.79, the hall's eight-cornered door 0.26);
//! - **no head over a body**: no compact primitive (its box between 2:3
//!   and 3:2 and at least 0.6 filled: a pixel-art head is a square) has
//!   under it, its top from half the compact one's height above its foot
//!   to a whole height below, another primitive a fifth wider that spans
//!   its centre: the torso or shoulder arc of a bust. The hall's door is
//!   compact, with nothing under it.
//!
//! [`flags_a_figure`] is run on a bust drawn the way the replaced glyph
//! drew its three people, so the rule is known to catch one.

use super::distinct_tests::{drawing, glyph_mask, grid, raster, GLYPH_JSON};

/// Words that name a figure; the drawing's file holds none.
const FIGURE_WORDS: [&str; 14] = [
    "person", "people", "figure", "head", "body", "torso", "shoulder", "user", "member", "friend",
    "buddy", "avatar", "man", "woman",
];

type Poly = [(f64, f64)];

/// A polygon's box `[left, top, right, bottom]`.
fn bounds(poly: &Poly) -> [f64; 4] {
    poly.iter().fold(
        [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
        |[l, t, r, b], &(x, y)| [l.min(x), t.min(y), r.max(x), b.max(y)],
    )
}

/// A simple polygon's area (the shoelace formula) and perimeter.
fn area_perimeter(poly: &Poly) -> (f64, f64) {
    let edges = poly.iter().zip(poly.iter().cycle().skip(1));
    let (twice, around) = edges.fold((0.0, 0.0), |(a, p), (&(x0, y0), &(x1, y1))| {
        (a + x0 * y1 - x1 * y0, p + (x1 - x0).hypot(y1 - y0))
    });
    (twice.abs() / 2.0, around)
}

/// A disc: eight or more corners, isoperimetric quotient 0.8 or more.
fn is_disc(poly: &Poly) -> bool {
    let (area, perimeter) = area_perimeter(poly);
    poly.len() >= 8 && 4.0 * std::f64::consts::PI * area / (perimeter * perimeter) >= 0.8
}

/// A compact primitive, the shape of a head: its box between 2:3 and 3:2,
/// filled to 0.6 or more.
fn is_compact(poly: &Poly) -> bool {
    let [l, t, r, b] = bounds(poly);
    let (wide, tall) = (r - l, b - t);
    let (area, _) = area_perimeter(poly);
    (2.0 / 3.0..=1.5).contains(&(wide / tall)) && area >= 0.6 * wide * tall
}

/// The first figure among `polys`, as `(what, index)`: a disc, or a compact
/// primitive with a body under it (see the module doc).
fn flags_a_figure(polys: &[&Poly]) -> Option<(&'static str, usize)> {
    let all: Vec<[f64; 4]> = polys.iter().map(|p| bounds(p)).collect();
    for (i, poly) in polys.iter().enumerate() {
        if is_disc(poly) {
            return Some(("a disc", i));
        }
        if !is_compact(poly) {
            continue;
        }
        let [l, t, r, b] = all[i];
        let centre = f64::midpoint(l, r);
        let body = all.iter().enumerate().any(|(j, &[bl, bt, br, _])| {
            j != i
                && (b - (b - t) / 2.0..=b + (b - t)).contains(&bt)
                && bl <= centre
                && centre <= br
                && br - bl >= 1.2 * (r - l)
        });
        if body {
            return Some(("a head over a body", i));
        }
    }
    None
}

/// A disc of `corners` corners, radius `r`, centred at `(x, y)`.
fn disc(x: f64, y: f64, r: f64, corners: u32) -> Vec<(f64, f64)> {
    (0..corners)
        .map(|k| {
            let a = std::f64::consts::TAU * f64::from(k) / f64::from(corners);
            (x + r * a.cos(), y + r * a.sin())
        })
        .collect()
}

/// The rule catches a figure: an octagon head over a shoulder arc, a square
/// pixel-art head over a torso, and the replaced glyph's three-person row.
#[test]
fn the_motif_rule_flags_figures() {
    let shoulders = vec![(5.0, 21.0), (8.0, 15.0), (16.0, 15.0), (19.0, 21.0)];
    let head = disc(12.0, 10.0, 3.5, 8);
    assert_eq!(flags_a_figure(&[&head, &shoulders]), Some(("a disc", 0)));
    let square = vec![(9.0, 5.0), (15.0, 5.0), (15.0, 11.0), (9.0, 11.0)];
    let torso = vec![(6.0, 12.0), (18.0, 12.0), (18.0, 22.0), (6.0, 22.0)];
    assert_eq!(
        flags_a_figure(&[&torso, &square]),
        Some(("a head over a body", 1))
    );
    let row: Vec<Vec<(f64, f64)>> = [3.0, 12.0, 21.0]
        .into_iter()
        .flat_map(|x| {
            let head = vec![
                (x - 1.5, 6.0),
                (x + 1.5, 6.0),
                (x + 1.5, 9.0),
                (x - 1.5, 9.0),
            ];
            let body = vec![
                (x - 3.0, 10.0),
                (x + 3.0, 10.0),
                (x + 3.0, 18.0),
                (x - 3.0, 18.0),
            ];
            [head, body]
        })
        .collect();
    let row: Vec<&Poly> = row.iter().map(Vec::as_slice).collect();
    assert!(flags_a_figure(&row).is_some(), "three people");
}

/// The Communities glyph has no figure in it, by name or by shape.
#[test]
fn the_glyph_draws_no_figure() {
    let json: serde_json::Value = serde_json::from_str(GLYPH_JSON).unwrap();
    let keys: Vec<&str> = json
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, ["ink", "shade", "viewBox"], "the drawing's keys");
    for layer in ["ink", "shade"] {
        for poly in json[layer].as_array().unwrap() {
            let bare = poly.as_array().unwrap().iter().all(|pt| {
                pt.as_array()
                    .is_some_and(|xy| xy.len() == 2 && xy.iter().all(serde_json::Value::is_number))
            });
            assert!(bare, "{layer}: a primitive that is not a bare point list");
        }
    }
    let text = GLYPH_JSON.to_lowercase();
    for word in FIGURE_WORDS {
        assert!(!text.contains(word), "the drawing names {word:?}");
    }
    let (_, polys) = drawing();
    let shapes: Vec<&Poly> = polys.iter().map(|(_, p)| p.as_slice()).collect();
    assert_eq!(flags_a_figure(&shapes), None, "{polys:?}");
}

/// The drawing at 1x and 2x across the 16 px Symbiosis's cover gives it
/// (18 x 17 less the svg's 1 px padding): every primitive shows on its own
/// at 1x (none vanishes), and the grids are the ones reviewed by eye, the
/// roof's pitch, both posts and the door apart. A change to the drawing
/// prints its new grids here for review.
#[test]
fn the_glyph_is_legible_at_1x_and_2x() {
    let (view, polys) = drawing();
    for (layer, poly) in &polys {
        let (alone, _) = raster(view, &[poly.as_slice()], 16);
        assert!(alone.contains(&true), "{layer} {poly:?} vanishes at 1x");
    }
    let (one, _) = glyph_mask(16);
    let (two, _) = glyph_mask(32);
    let (one, two) = (grid(&one, 16), grid(&two, 32));
    assert_eq!(one, AT_1X, "1x:\n{one}");
    assert_eq!(two, AT_2X, "2x:\n{two}");
}

/// The glyph 16 px across, as reviewed.
const AT_1X: &str = "\
................\n\
.....######.....\n\
..###......###..\n\
.#............#.\n\
.#............#.\n\
.#.....##.....#.\n\
.#.....##.....#.\n\
.#.....##.....#.\n\
................";

/// The glyph 32 px across, as reviewed.
const AT_2X: &str = "\
................................\n\
.............######.............\n\
...........##########...........\n\
.........######..######.........\n\
......######........######......\n\
....#####..............#####....\n\
.####......................####.\n\
.##..........................##.\n\
.##..........................##.\n\
.##...........####...........##.\n\
.##...........####...........##.\n\
.##...........#..#...........##.\n\
.##...........#..#...........##.\n\
.##...........#..#...........##.\n\
.##...........#..#...........##.\n\
................................\n\
................................";
