//! The user configuration file, `config.toml`: one strict schema read by
//! `rekindled` (its `[network]`), the TUI (its `[tui]`) and
//! `rekindle config validate` (all of it). Every table rejects unknown
//! keys, so a typo is an error wherever the file is read.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use super::TransportConfig;

/// The config format this build reads.
pub const CONFIG_VERSION: u32 = 1;

/// The theme that wears the skin chosen in the desktop app and changes with
/// it, and is the terminal's own until that skin is known. Every other theme
/// stays as it was chosen, whatever the desktop wears.
pub const DESKTOP_THEME: &str = "desktop";

/// `config.toml`, after its layers are merged.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UserConfig {
    /// Format version of the file.
    #[serde(default = "default_config_version")]
    pub config_version: u32,

    /// Network and transport settings, consumed by `rekindled`.
    #[serde(default)]
    pub network: TransportConfig,

    /// Terminal UI settings, consumed by `rekindle-tui`.
    #[serde(default)]
    pub tui: TuiSection,
}

impl Default for UserConfig {
    fn default() -> Self {
        Self {
            config_version: CONFIG_VERSION,
            network: TransportConfig::default(),
            tui: TuiSection::default(),
        }
    }
}

impl UserConfig {
    /// Check every section.
    ///
    /// # Errors
    /// The first violated constraint, naming its key.
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.config_version != CONFIG_VERSION {
            return Err(ConfigError::new(
                "config_version",
                format!("{CONFIG_VERSION} (this build's format)"),
            ));
        }
        self.network.validate()?;
        self.tui.validate()
    }
}

/// `[tui]`: terminal UI settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TuiSection {
    /// A theme the terminal UI ships ([`DESKTOP_THEME`], `terminal`,
    /// `rekindle-dark`, `rekindle-light`, `rekindle-hc-dark`,
    /// `rekindle-hc-light`, or one of opaline's) or the path of a theme file.
    /// `terminal` keeps the terminal's own ground.
    #[serde(default = "default_theme")]
    pub theme: String,

    /// How panels are told apart: `quiet` or `pipes`.
    #[serde(default)]
    pub chrome: Chrome,

    /// Mouse support.
    #[serde(default = "default_true")]
    pub mouse: bool,

    /// Whether a pane slides to its new place. Off draws it there at once.
    #[serde(default = "default_true")]
    pub animations: bool,

    /// The keys to begin with.
    #[serde(default)]
    pub keymap: KeymapPreset,

    /// Keys that differ from the preset, by table: `[tui.keys.normal]`. The
    /// terminal UI names each one it cannot use and keeps the preset's.
    #[serde(default)]
    pub keys: KeyTables,

    /// The most frames drawn in a second. Nothing is drawn while nothing
    /// changes.
    #[serde(default = "default_frame_rate")]
    pub frame_rate: f64,

    /// Community selected on startup.
    #[serde(default)]
    pub default_community: Option<String>,
}

/// How the terminal UI tells its panels apart: the look of everything
/// around what is read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Chrome {
    /// No frames: a panel ends in one seam, its title is a line of its
    /// own, and space and ground do the rest.
    #[default]
    Quiet,
    /// Every panel in a frame whose edges say things: its title and its
    /// place in the top edge, its scroll mark in the right one.
    Pipes,
}

impl Chrome {
    /// Its name in the config file.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Quiet => "quiet",
            Self::Pipes => "pipes",
        }
    }

    /// The other look.
    #[must_use]
    pub const fn other(self) -> Self {
        match self {
            Self::Quiet => Self::Pipes,
            Self::Pipes => Self::Quiet,
        }
    }
}

/// The keymaps that come with the terminal UI.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeymapPreset {
    #[default]
    Default,
    Vim,
    Emacs,
    Tmux,
}

/// Bindings by table, then by chord: `"ctrl-w v" = "split-right"`.
pub type KeyTables = BTreeMap<String, BTreeMap<String, KeyRules>>;

/// What a chord does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum KeyRules {
    /// One action, always. `none` unbinds the chord.
    Always(String),
    /// The first rule whose condition holds.
    When(Vec<KeyRule>),
}

/// One action of a chord, and when it is the one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyRule {
    #[serde(rename = "do")]
    pub action: String,
    /// Conditions joined by `&&`, each negated by a leading `!`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<String>,
}

impl Default for TuiSection {
    fn default() -> Self {
        Self {
            theme: default_theme(),
            chrome: Chrome::default(),
            mouse: true,
            animations: true,
            keymap: KeymapPreset::default(),
            keys: KeyTables::new(),
            frame_rate: default_frame_rate(),
            default_community: None,
        }
    }
}

impl TuiSection {
    /// # Errors
    /// The first violated constraint, naming its `tui.` key.
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.theme.is_empty() {
            return Err(ConfigError::new("tui.theme", "a theme name"));
        }
        if !(self.frame_rate > 0.0 && self.frame_rate <= 120.0) {
            return Err(ConfigError::new(
                "tui.frame_rate",
                "greater than 0, at most 120",
            ));
        }
        Ok(())
    }
}

/// A config value outside what its key accepts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    key: String,
    expected: String,
}

impl ConfigError {
    pub fn new(key: impl Into<String>, expected: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            expected: expected.into(),
        }
    }

    /// The offending key, e.g. `network.gossip_ttl`.
    #[must_use]
    pub fn key(&self) -> &str {
        &self.key
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: expected {}", self.key, self.expected)
    }
}

impl std::error::Error for ConfigError {}

fn default_config_version() -> u32 {
    CONFIG_VERSION
}
fn default_theme() -> String {
    DESKTOP_THEME.into()
}
fn default_true() -> bool {
    true
}
fn default_frame_rate() -> f64 {
    120.0
}

#[cfg(test)]
#[path = "user_tests.rs"]
mod tests;
