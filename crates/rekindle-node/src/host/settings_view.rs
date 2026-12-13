//! The selected tab in the desktop Settings view, kept across webview mounts.

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use super::Host;

/// A settings tab, as named by `src/windows/SettingsWindow.tsx`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SettingsTab {
    #[default]
    Profile,
    Application,
    Appearance,
    Notifications,
    Audio,
    Video,
    Privacy,
    Devices,
    Mobile,
    About,
}

/// A Settings choice and its order among menu and in-window selections.
#[derive(Debug, Clone, Copy, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsTabRequest {
    pub tab: SettingsTab,
    pub revision: u64,
}

#[derive(Default)]
pub(super) struct SettingsView(Mutex<SettingsTabRequest>);

impl Host {
    /// Read the current selection when the Settings webview mounts.
    #[must_use]
    pub fn settings_tab(&self) -> SettingsTabRequest {
        *self.settings_view.0.lock()
    }

    /// Record an explicit selection from a menu or the Settings rail.
    #[must_use]
    pub fn select_settings_tab(&self, tab: SettingsTab) -> SettingsTabRequest {
        let mut selected = self.settings_view.0.lock();
        *selected = SettingsTabRequest {
            tab,
            revision: selected.revision + 1,
        };
        *selected
    }
}
