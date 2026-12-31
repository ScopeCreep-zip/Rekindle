use super::*;

// ── Sanitization: ANSI injection ─────────────────────────────────

#[test]
fn validate_display_name_trims() {
    assert_eq!(validate_display_name("  alice  ").unwrap(), "alice");
}

#[test]
fn validate_display_name_rejects_empty() {
    assert!(validate_display_name("").is_err());
    assert!(validate_display_name("   ").is_err());
}

#[test]
fn validate_display_name_rejects_long() {
    let long = "a".repeat(65);
    assert!(validate_display_name(&long).is_err());
}

#[test]
fn validate_display_name_accepts_max_length() {
    let max = "a".repeat(64);
    assert!(validate_display_name(&max).is_ok());
}

#[test]
fn validate_display_name_rejects_control_chars() {
    assert!(validate_display_name("hello\x00world").is_err());
    assert!(validate_display_name("hello\x1bworld").is_err());
    assert!(validate_display_name("hello\x07world").is_err());
}

#[test]
fn validate_display_name_accepts_unicode() {
    assert_eq!(validate_display_name("日本語").unwrap(), "日本語");
    assert_eq!(validate_display_name("émile").unwrap(), "émile");
    assert_eq!(validate_display_name("🔥 fire").unwrap(), "🔥 fire");
}

// ── Pictures ───────────────────────────────────────────────────

#[test]
fn a_picture_is_read_as_the_kind_its_name_declares() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("den.PNG");
    std::fs::write(&file, [1, 2, 3]).unwrap();
    assert_eq!(
        read_picture(&file).unwrap(),
        (vec![1, 2, 3], ImageKind::Png)
    );
}

#[test]
fn a_file_that_is_no_picture_or_too_large_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let text = dir.path().join("den.txt");
    std::fs::write(&text, "hello").unwrap();
    assert!(read_picture(&text).is_err());

    let large = dir.path().join("den.png");
    let file = std::fs::File::create(&large).unwrap();
    file.set_len(MAX_PICTURE_FILE + 1).unwrap();
    let refused = read_picture(&large).unwrap_err().to_string();
    assert!(refused.contains("at most"), "{refused}");
}

// ── Name validation (community/channel) ────────────────────────

#[test]
fn validate_name_rejects_empty() {
    assert!(validate_name("", "Channel").is_err());
    assert!(validate_name("   ", "Channel").is_err());
}

#[test]
fn validate_name_rejects_long() {
    let long = "a".repeat(101);
    assert!(validate_name(&long, "Community").is_err());
}

#[test]
fn validate_name_accepts_max() {
    let max = "a".repeat(100);
    assert!(validate_name(&max, "Community").is_ok());
}

#[test]
fn validate_name_rejects_control_chars() {
    assert!(validate_name("hello\x00world", "Channel").is_err());
}

#[test]
fn validate_name_trims_whitespace() {
    assert_eq!(validate_name("  general  ", "Channel").unwrap(), "general");
}
