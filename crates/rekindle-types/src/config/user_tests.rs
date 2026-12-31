use super::*;

#[test]
fn the_default_file_is_valid() {
    assert!(UserConfig::default().validate().is_ok());
    let parsed: UserConfig = toml::from_str("").unwrap();
    assert!(parsed.validate().is_ok());
}

#[test]
fn unknown_sections_and_keys_are_errors() {
    assert!(toml::from_str::<UserConfig>("[global]\nnamespace = \"x\"").is_err());
    assert!(toml::from_str::<UserConfig>("[tui]\nthme = \"x\"").is_err());
    assert!(toml::from_str::<UserConfig>("[network]\ngossip = 3").is_err());
}

#[test]
fn the_look_is_one_of_two_names_and_the_quiet_one_when_unsaid() {
    let said = |text: &str| toml::from_str::<UserConfig>(text).map(|config| config.tui.chrome);
    assert_eq!(said("").unwrap(), Chrome::Quiet);
    assert_eq!(said("[tui]\nchrome = \"pipes\"").unwrap(), Chrome::Pipes);
    assert_eq!(said("[tui]\nchrome = \"quiet\"").unwrap(), Chrome::Quiet);
    assert!(said("[tui]\nchrome = \"boxes\"").is_err());
    for chrome in [Chrome::Quiet, Chrome::Pipes] {
        assert_eq!(
            said(&format!("[tui]\nchrome = \"{}\"", chrome.name())).unwrap(),
            chrome
        );
        assert_eq!(chrome.other().other(), chrome);
        assert_ne!(chrome.other(), chrome);
    }
}

#[test]
fn the_theme_follows_the_desktop_until_one_is_named() {
    let said = |text: &str| toml::from_str::<UserConfig>(text).map(|config| config.tui.theme);
    assert_eq!(said("").unwrap(), DESKTOP_THEME);
    assert_eq!(said("[tui]\ntheme = \"nord\"").unwrap(), "nord");
}

#[test]
fn sections_validate() {
    let mut cfg = UserConfig::default();
    cfg.tui.frame_rate = 0.0;
    assert_eq!(cfg.validate().unwrap_err().key(), "tui.frame_rate");
    let cfg = UserConfig {
        config_version: 2,
        ..UserConfig::default()
    };
    assert_eq!(cfg.validate().unwrap_err().key(), "config_version");
}
