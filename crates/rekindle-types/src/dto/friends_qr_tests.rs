use super::qr_text;

#[test]
fn host_modules_render_identically_to_the_upstream_encoder() {
    use qrcode::{render::unicode::Dense1x2, Color, QrCode};

    let code = QrCode::new(b"rekindle QR rendering regression").expect("QR payload");
    let rows: Vec<String> = code
        .to_colors()
        .chunks(code.width())
        .map(|row| {
            row.iter()
                .map(|cell| if *cell == Color::Dark { '1' } else { '0' })
                .collect()
        })
        .collect();
    let expected = code
        .render::<Dense1x2>()
        .dark_color(Dense1x2::Light)
        .light_color(Dense1x2::Dark)
        .module_dimensions(1, 1)
        .build();
    let actual = qr_text(&rows).expect("valid modules");
    assert_eq!(actual, expected);
    assert_eq!(actual.lines().count(), (code.width() + 8).div_ceil(2));
    assert!(actual
        .lines()
        .all(|line| line.chars().count() == code.width() + 8));
}

#[test]
fn malformed_modules_are_refused_before_the_renderer_can_panic() {
    for rows in [
        vec![],
        vec![String::new()],
        vec!["10".into()],
        vec!["10".into(), "0x".into()],
        vec!["0".repeat(178); 178],
    ] {
        assert!(qr_text(&rows).is_err());
    }
}
