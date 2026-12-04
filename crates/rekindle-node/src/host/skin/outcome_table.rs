//! The outcome table as the e2e oracle reads it (plan item 15 (b)): one
//! row per action kind and per app control the critique named, each with
//! what the real-app walk can observe. Compiled for the tests and the
//! WebDriver build only (`webdriver-test`, debug), whose
//! `/wdio/skin-outcomes` route serves [`table_json`].

use rekindle_types::dto::skin_action::{EngineView, SkinAction as A};
use serde::Serialize;

use super::outcomes::{outcome, ActionOutcome};

impl ActionOutcome {
    /// The outcomes the real-app walk can observe for it, in its own
    /// vocabulary (`e2e/app/clickables.ts` `Outcome`). A press the Host
    /// refuses for the window's state shows `refused` instead, with the
    /// words the press answered.
    #[must_use]
    pub const fn observed(self) -> &'static [&'static str] {
        match self {
            Self::OpensWindow { .. } => &["windowOpened"],
            Self::OpensDialog { .. } => &["dialogShown"],
            Self::OpensMenu => &["menuOpened"],
            Self::ShowsReview { .. } => &["reviewShown"],
            Self::Toggles { .. } => &["stateToggled", "viewChanged"],
            Self::Sends { .. } => &["stateToggled", "toastShown"],
            Self::ShowsRefusal => &["refused"],
        }
    }
}

/// An app-drawn control's row (the critique's CO08, CO20, G07): keyed by
/// the control's `data-control` name, whose press the Host's state decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppControl {
    pub key: &'static str,
    pub outcome: ActionOutcome,
    /// When the press is refused instead, and why (the Host's words).
    pub refused_when: &'static str,
}

/// The app-drawn controls whose outcomes the critique asked to declare.
pub const APP_CONTROLS: [AppControl; 4] = [
    // CO08: Select Messages enters the selection mode, empty or not.
    AppControl {
        key: "selectMessages",
        outcome: ActionOutcome::Toggles {
            state: "selectionMode",
            visual: "the control's pressed state and each row's check",
        },
        refused_when: "never: an empty channel shows the empty selection bar",
    },
    // CO20: the members toggle opens the pane, and closes it when shown.
    AppControl {
        key: "membersToggle",
        outcome: ActionOutcome::Toggles {
            state: "membersPane",
            visual: "aria-pressed and the members pane",
        },
        refused_when: "never",
    },
    // G07: a pending group's Send and Call are refused with the Host's words.
    AppControl {
        key: "groupSend",
        outcome: ActionOutcome::Sends {
            event: "GroupDmSend",
        },
        refused_when: "the group is a pending invite",
    },
    AppControl {
        key: "groupCall",
        outcome: ActionOutcome::OpensWindow { window: "call" },
        refused_when: "the group is a pending invite",
    },
];

/// One served row of the table, by action kind (the `SkinAction` tag).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutcomeRow {
    /// `SkinAction`'s `kind` on the wire (`hostVoiceChat`, `menu`), or an
    /// app control's key under `app.`.
    pub action: String,
    pub outcome: ActionOutcome,
    /// [`ActionOutcome::observed`].
    pub observed: Vec<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refused_when: Option<&'static str>,
}

/// The wire kind of `action` (`SkinAction`'s serde tag).
#[must_use]
pub fn kind(action: &A) -> String {
    serde_json::to_value(action)
        .ok()
        .and_then(|v| v.get("kind").and_then(|k| k.as_str()).map(str::to_owned))
        .unwrap_or_default()
}

/// The whole table: one row per action kind in [`samples`], then the app
/// controls.
#[must_use]
pub fn table() -> Vec<OutcomeRow> {
    let mut rows: Vec<OutcomeRow> = Vec::new();
    for action in samples() {
        let action_kind = kind(&action);
        if rows.iter().any(|r| r.action == action_kind) {
            continue;
        }
        let outcome = outcome(&action);
        rows.push(OutcomeRow {
            action: action_kind,
            outcome,
            observed: outcome.observed().to_vec(),
            refused_when: None,
        });
    }
    rows.extend(APP_CONTROLS.iter().map(|c| OutcomeRow {
        action: format!("app.{}", c.key),
        outcome: c.outcome,
        observed: c.outcome.observed().to_vec(),
        refused_when: Some(c.refused_when),
    }));
    rows
}

/// One sample of every action variant, for the table and its tests.
#[must_use]
pub fn samples() -> Vec<A> {
    use rekindle_types::dto::skin_action::{
        AnimateSpec, ChosenSkin, EngineMenu, NodeState, OverlayPart, PackUrl, PopupRef,
        SkinSettingsTab, SoundRef, TileRef,
    };
    use rekindle_types::dto::skin_tree_role::Edge;
    use rekindle_types::presence::SessionStatus;
    let spec = AnimateSpec {
        delay: 1,
        repeat: None,
        action: None,
    };
    vec![
        A::DragWindow,
        A::Minimize,
        A::Maximize,
        A::Close,
        A::Resize(Edge::Left),
        A::Menu(EngineMenu::File),
        A::ContextMenu(EngineMenu::Sys),
        A::ShowView(EngineView::Friends),
        A::ShowView(EngineView::Notifications),
        A::GroupPage { group: 1, page: 0 },
        A::ShowTile(TileRef::This),
        A::HideTile(TileRef::This),
        A::LaunchPopup(PopupRef {
            popup: "Infoskin".into(),
        }),
        A::Animate(spec),
        A::AnimateStop,
        A::AnimationStart { group: 1, spec },
        A::AnimationStop { group: 1 },
        A::SetState(NodeState::Down),
        A::AddFriend,
        A::ChatFriend,
        A::ProfileFriend,
        A::ViewProfile,
        A::JoinFriend,
        A::SendMessage,
        A::VoiceChat,
        A::HostVoiceChat,
        A::LeaveVoiceChat,
        A::GroupVoiceChat,
        A::HostGroupVoiceChat,
        A::LeaveGroupVoiceChat,
        A::CancelVoiceChat,
        A::EndVoiceChat,
        A::MuteSelf,
        A::UnmuteSelf,
        A::ShowVoiceWindow,
        A::HostGameLobby,
        A::JoinGameLobby,
        A::LeaveGameLobby,
        A::LaunchGameLobby,
        A::AddServer,
        A::RefreshServer,
        A::StartDownload,
        A::StopDownload,
        A::OpenDownload,
        A::DownloadInfo,
        A::NewRoom,
        A::CreateRoom,
        A::EnterRoom,
        A::EnterAttachedRoom,
        A::JoinRoom,
        A::InviteUsersToRoom,
        A::DeleteSelected,
        A::OpenSelected,
        A::UploadSelected,
        A::SearchFor,
        A::LaunchUrl(PackUrl {
            url: "https://example.org/".into(),
        }),
        A::PlaySound(SoundRef {
            sound: "OfflineSound".into(),
        }),
        A::ShowWindow,
        A::HideWindow,
        A::DialogOk,
        A::DialogCancel,
        A::EnableOverlay(OverlayPart::Fps),
        A::DisableOverlay(OverlayPart::Fps),
        A::UpdateClock,
        A::TackWindow,
        A::UntackWindow,
        A::OpenOverlayOptions,
        A::AttachedClose,
        A::BrowseBack,
        A::BrowseForward,
        A::NewChat,
        A::NewGroup,
        A::CreateCommunity,
        A::JoinCommunity,
        A::ShowSettings(SkinSettingsTab::Audio),
        A::ShowShortcuts,
        A::ReportBug,
        A::SetStatus(SessionStatus::Away),
        A::LogOff,
        A::Quit,
        A::CopyKey,
        A::EditName,
        A::ShowSafetyNumber,
        A::ShowGameInvite,
        A::VideoChat,
        A::OpenNotifications,
        A::OpenCommunity,
        A::LeaveCommunity,
        A::StartCommunity,
        A::AlwaysOnTop,
        A::UseSkin(ChosenSkin {
            id: "builtin:onyx".into(),
        }),
    ]
}

/// The table as JSON, for the WebDriver build's `/wdio/skin-outcomes`
/// route (`webdriver-test`, debug builds only).
#[cfg(all(feature = "webdriver-test", debug_assertions))]
#[must_use]
pub fn table_json() -> serde_json::Value {
    serde_json::to_value(table()).unwrap_or(serde_json::Value::Null)
}
