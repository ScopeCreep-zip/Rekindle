//! The buddy list's engine menus. Established cascade paths stay stable
//! while the Host binds confirmation, skin selection and capability state.

use super::{act, cascade, danger, on, sep};
use super::{live, Capability, MenuNode, SkinSettingsTab, TargetKind, A};

/// The buddy list's Rekindle menu.
pub(super) fn main_file() -> Vec<MenuNode> {
    vec![
        cascade(
            "file.friends",
            "Friends",
            vec![
                on(
                    "file.friends.addFriend",
                    "Add Friend…",
                    A::AddFriend,
                    TargetKind::Window,
                    Some(Capability::AddFriend),
                ),
                act("file.friends.newChat", "New Chat…", A::NewChat),
                act("file.friends.newGroup", "New Group…", A::NewGroup),
            ],
        ),
        cascade(
            "file.communities",
            "Communities",
            vec![
                act(
                    "file.communities.create",
                    "Create Community…",
                    A::CreateCommunity,
                ),
                act("file.communities.join", "Join Community…", A::JoinCommunity),
            ],
        ),
        act("file.notifications", "Notifications", A::OpenNotifications),
        sep("file.sep.account"),
        act(
            "file.profile",
            "Profile",
            A::ShowSettings(SkinSettingsTab::Profile),
        ),
        cascade(
            "file.account",
            "Account",
            vec![
                act(
                    "file.account.privacy",
                    "Privacy",
                    A::ShowSettings(SkinSettingsTab::Privacy),
                ),
                act(
                    "file.account.about",
                    "About",
                    A::ShowSettings(SkinSettingsTab::About),
                ),
            ],
        ),
        sep("file.sep.session"),
        act("file.logOff", "Log Off", A::LogOff),
        act("file.close", "Close", A::Close),
        sep("file.sep.exit"),
        danger(act("file.exit", "Exit", A::Quit)),
    ]
}

/// The buddy list's Tools menu.
pub(super) fn main_tools() -> Vec<MenuNode> {
    vec![
        act(
            "tools.options",
            "Options",
            A::ShowSettings(SkinSettingsTab::Application),
        ),
        cascade(
            "tools.preferences",
            "Preferences",
            vec![
                act(
                    "tools.preferences.notifications",
                    "Alert Preferences",
                    A::ShowSettings(SkinSettingsTab::Notifications),
                ),
                act(
                    "tools.preferences.audio",
                    "Audio",
                    A::ShowSettings(SkinSettingsTab::Audio),
                ),
            ],
        ),
        sep("tools.sep.skin"),
        cascade(
            "tools.skin",
            "Skin",
            vec![
                MenuNode::RadioGroup {
                    id: live::SKIN.to_owned(),
                    label: "Skin".to_owned(),
                    selected: None,
                    options: Vec::new(),
                    refusal: None,
                },
                sep("tools.skin.sep.manage"),
                act(
                    "tools.skin.manage",
                    "Skins",
                    A::ShowSettings(SkinSettingsTab::Appearance),
                ),
            ],
        ),
        sep("tools.sep.calls"),
        act(
            "tools.groupCall",
            "Start Group Call…",
            A::HostGroupVoiceChat,
        ),
        act("tools.shortcuts", "Keyboard Shortcuts", A::ShowShortcuts),
    ]
}
