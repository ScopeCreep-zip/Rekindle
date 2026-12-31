#[test]
fn a_concurrent_edit_is_preserved_and_the_temporary_file_is_removed() {
    use std::io::Write as _;

    let dir = tempfile::tempdir().expect("configuration directory");
    let path = dir.path().join("config.toml");
    let original = "[tui]\ntheme = 'old'\n";
    std::fs::write(&path, original).expect("original configuration");
    let mut temporary = tempfile::NamedTempFile::new_in(dir.path()).expect("pending replacement");
    temporary
        .write_all(b"[tui]\ntheme = 'proposed'\n")
        .expect("proposal");
    let temporary_path = temporary.path().to_owned();
    let concurrent = "[tui]\ntheme = 'other-editor'\n";
    std::fs::write(&path, concurrent).expect("concurrent edit");
    assert!(matches!(
        super::persist_unchanged(temporary, &path, Some(original)),
        Err(super::SaveError::Changed)
    ));
    assert_eq!(
        std::fs::read_to_string(&path).expect("preserved edit"),
        concurrent
    );
    assert!(
        !temporary_path.exists(),
        "failed save cleans its temporary file"
    );
}

#[test]
fn nested_shortcut_write_preserves_literal_keys_and_sibling_tables() {
    let dir = tempfile::tempdir().expect("configuration directory");
    let path = dir.path().join("config.toml");
    std::fs::write(&path, "# shortcuts\n[tui.keys.normal]\n'ctrl-x' = 'help' # retained\n[tui.keys.page]\n'ctrl-x' = 'search'\n").expect("configuration");
    super::write_path(
        &path,
        &["tui", "keys", "normal"],
        "space .",
        toml_edit::value("themes"),
    )
    .expect("save literal chord");
    let text = std::fs::read_to_string(&path).expect("saved configuration");
    assert!(text.contains("# shortcuts"));
    assert!(text.contains("# retained"));
    let loaded: toml::Table = text.parse().expect("TOML");
    assert_eq!(
        loaded["tui"]["keys"]["normal"]["space ."].as_str(),
        Some("themes")
    );
    assert_eq!(
        loaded["tui"]["keys"]["normal"]["ctrl-x"].as_str(),
        Some("help")
    );
    assert_eq!(
        loaded["tui"]["keys"]["page"]["ctrl-x"].as_str(),
        Some("search")
    );
}

fn write_value(
    path: &std::path::Path,
    section: &str,
    key: &str,
    value: toml_edit::Item,
) -> Result<(), super::SaveError> {
    super::write_path(path, &[section], key, value)
}
fn write_string(
    path: &std::path::Path,
    section: &str,
    key: &str,
    value: &str,
) -> Result<(), super::SaveError> {
    write_value(path, section, key, toml_edit::value(value))
}

#[test]
fn saving_preserves_comments_and_other_preferences() {
    let dir = tempfile::tempdir().expect("temporary config directory");
    let path = dir.path().join("config.toml");
    std::fs::write(
        &path,
        "# Personal preferences\n[tui]\ntheme = 'old' # colours\nanimations = false\n",
    )
    .expect("config");
    write_string(&path, "tui", "theme", "new").expect("saved theme");
    let text = std::fs::read_to_string(path).expect("saved config");
    assert!(text.contains("# Personal preferences"));
    assert!(text.contains("# colours"));
    assert!(text.contains("animations = false"));
    let parsed: toml::Table = text.parse().expect("valid TOML");
    assert_eq!(parsed["tui"]["theme"].as_str(), Some("new"));
}

#[test]
fn invalid_configuration_is_preserved() {
    let dir = tempfile::tempdir().expect("temporary config directory");
    let path = dir.path().join("config.toml");
    std::fs::write(&path, "[broken").expect("config");
    assert!(write_string(&path, "tui", "theme", "new").is_err());
    assert_eq!(std::fs::read_to_string(path).expect("config"), "[broken");
}

#[test]
fn personal_layer_precedence_matches_reload() {
    let dir = tempfile::tempdir().expect("configuration directory");
    let base = dir.path().join("config.toml");
    let dropins = dir.path().join("config.d");
    std::fs::create_dir(&dropins).expect("drop-in directory");
    std::fs::write(&base, "[tui]\ntheme = 'base'\n").expect("base");
    let early = dropins.join("10-first.toml");
    let late = dropins.join("90-last.toml");
    // Creation order must not decide precedence.
    std::fs::write(&late, "[tui]\nanimations = false\n").expect("late");
    std::fs::write(&early, "[tui]\ntheme = 'early'\n").expect("early");
    let mut layers = vec![super::Layer::File(base), super::Layer::DropIns(dropins)];
    assert_eq!(super::personal_target(&layers).expect("target"), late);
    write_string(&late, "tui", "theme", "saved").expect("save");
    let loaded: toml::Table = super::super::load_layers(&layers).expect("reload");
    assert_eq!(loaded["tui"]["theme"].as_str(), Some("saved"));
    assert_eq!(loaded["tui"]["animations"].as_bool(), Some(false));
    let environment = dir.path().join("environment.toml");
    layers.push(super::Layer::File(environment.clone()));
    assert_eq!(
        super::personal_target(&layers).expect("optional target"),
        environment
    );
    let explicit = dir.path().join("explicit.toml");
    layers.push(super::Layer::Required(explicit.clone()));
    assert!(matches!(
        super::personal_target(&layers),
        Err(super::SaveError::Layers(super::LayerError::Missing(_)))
    ));
    assert!(
        !explicit.exists(),
        "required configuration must not be created"
    );
    std::fs::write(&explicit, "[tui]\n").expect("explicit config");
    assert_eq!(
        super::personal_target(&layers).expect("explicit target"),
        explicit
    );
}

#[test]
fn boolean_preference_survives_reload() {
    let dir = tempfile::tempdir().expect("configuration directory");
    let path = dir.path().join("config.toml");
    write_value(&path, "tui", "animations", toml_edit::value(false)).expect("save motion");
    let loaded: toml::Table =
        super::super::load_layers(&[super::Layer::Required(path)]).expect("reload motion");
    assert_eq!(loaded["tui"]["animations"].as_bool(), Some(false));
}

#[cfg(unix)]
#[test]
fn saving_through_a_link_preserves_the_link_and_target_permissions() {
    use std::os::unix::fs::{symlink, PermissionsExt};

    let dir = tempfile::tempdir().expect("configuration directory");
    let path = dir.path().join("actual.toml");
    let link = dir.path().join("config.toml");
    std::fs::write(&path, "[tui]\ntheme = 'old'\n").expect("config");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).expect("permissions");
    symlink("actual.toml", &link).expect("relative link");
    write_string(&link, "tui", "theme", "new").expect("save through link");
    assert_eq!(
        std::fs::read_link(&link).expect("preserved link"),
        std::path::Path::new("actual.toml")
    );
    assert_eq!(
        std::fs::metadata(&path)
            .expect("target")
            .permissions()
            .mode()
            & 0o777,
        0o640
    );
    let loaded: toml::Table =
        super::super::load_layers(&[super::Layer::Required(link)]).expect("reload link");
    assert_eq!(loaded["tui"]["theme"].as_str(), Some("new"));
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o440)).expect("read only");
    let before = std::fs::read(&path).expect("original");
    assert!(
        matches!(write_string(&path, "tui", "theme", "refused"), Err(super::SaveError::Io(error)) if error.kind() == std::io::ErrorKind::PermissionDenied)
    );
    assert_eq!(std::fs::read(&path).expect("unchanged"), before);
}
