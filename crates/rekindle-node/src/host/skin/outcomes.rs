//! Every skin action's declared, observable outcome (plan item 15 (b)),
//! next to the action table ([`super::actions::map`]) so the real-app
//! oracle and the dispatch cannot drift: [`outcome`] is an exhaustive
//! match over [`SkinAction`] (a new action does not compile without its
//! row), and `outcomes_tests` checks each row against what `map` answers.
//! The same table covers the app-drawn controls the critique named
//! (`outcome_table::APP_CONTROLS`). The e2e oracle reads
//! `outcome_table::table` over the WebDriver build's `/wdio/skin-outcomes`
//! route only (`webdriver-test`, debug); the press trace writes each
//! press's declared outcome beside what it mapped to.

use rekindle_types::dto::skin_action::{EngineView, SkinAction as A};
use serde::Serialize;

/// What pressing a control does, as the window shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase", tag = "kind")]
pub enum ActionOutcome {
    /// Opens window `window`.
    OpensWindow { window: &'static str },
    /// Opens the window's dialog `panel` (a window of its own kind).
    OpensDialog { panel: &'static str },
    /// Opens the engine menu its trigger names.
    OpensMenu,
    /// Shows the Host's intent review `review` before anything happens.
    ShowsReview { review: &'static str },
    /// Toggles state `state`, shown by `visual`.
    Toggles {
        state: &'static str,
        visual: &'static str,
    },
    /// Sends or emits `event` (an `IpcRequest` or a shell operation).
    Sends { event: &'static str },
    /// Shows the Host's refusal words for a feature not built yet (the
    /// words are the press's own answer, naming the plan row).
    ShowsRefusal,
}

impl ActionOutcome {
    /// The outcome's kind, as the press trace writes it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::OpensWindow { .. } => "opensWindow",
            Self::OpensDialog { .. } => "opensDialog",
            Self::OpensMenu => "opensMenu",
            Self::ShowsReview { .. } => "showsReview",
            Self::Toggles { .. } => "toggles",
            Self::Sends { .. } => "sends",
            Self::ShowsRefusal => "showsRefusal",
        }
    }
}

const fn window(window: &'static str) -> ActionOutcome {
    ActionOutcome::OpensWindow { window }
}

const fn dialog(panel: &'static str) -> ActionOutcome {
    ActionOutcome::OpensDialog { panel }
}

const fn toggles(state: &'static str, visual: &'static str) -> ActionOutcome {
    ActionOutcome::Toggles { state, visual }
}

const fn sends(event: &'static str) -> ActionOutcome {
    ActionOutcome::Sends { event }
}

const fn review(review: &'static str) -> ActionOutcome {
    ActionOutcome::ShowsReview { review }
}

/// `action`'s outcome when it runs (a press the window's state refuses
/// shows the Host's words instead, the same as its capability's).
#[must_use]
pub fn outcome(action: &A) -> ActionOutcome {
    use ActionOutcome::{OpensMenu, ShowsRefusal};
    match action {
        A::DragWindow => toggles("windowPosition", "window moves"),
        A::Resize(_) => toggles("windowSize", "window resizes"),
        A::Minimize => toggles("windowMinimized", "window minimizes"),
        A::Maximize => toggles("windowMaximized", "window fills the screen"),
        A::Close => toggles("windowShown", "window closes or hides to the tray"),
        A::AlwaysOnTop => toggles("alwaysOnTop", "the menu's Always on Top check"),
        A::Menu(_) | A::ContextMenu(_) => OpensMenu,
        A::ShowView(EngineView::Notifications) | A::OpenNotifications => {
            dialog("notifications")
        }
        A::ShowView(_) => toggles("view", "the view and its tab's selected art"),
        A::GroupPage { .. } => toggles("controlGroupPage", "the group's shown page"),
        A::ShowTile(_) | A::HideTile(_) => toggles("tileShown", "the tile shows or hides"),
        A::LaunchPopup(_) => window("popup"),
        A::Animate(_) | A::AnimateStop | A::AnimationStart { .. } | A::AnimationStop { .. } => {
            toggles("animation", "the tile's art animates")
        }
        A::SetState(_) => toggles("nodeState", "the node's state art"),
        A::PlaySound(_) => sends("PlaySound"),
        A::AddFriend => dialog("addFriend"),
        A::NewChat => dialog("newChat"),
        A::NewGroup | A::NewRoom | A::CreateRoom => dialog("newGroup"),
        A::ChatFriend | A::SendMessage => window("chat"),
        A::ProfileFriend | A::ViewProfile => window("profile"),
        A::ShowSafetyNumber => window("safetyNumber"),
        A::ShowGameInvite => dialog("gameInvite"),
        A::JoinFriend | A::JoinGameLobby | A::LaunchGameLobby => review("gameLaunch"),
        A::VoiceChat
        | A::HostVoiceChat
        | A::VideoChat
        | A::GroupVoiceChat => window("call"),
        A::HostGroupVoiceChat => dialog("startGroupCall"),
        A::LeaveVoiceChat | A::LeaveGroupVoiceChat | A::CancelVoiceChat | A::EndVoiceChat => {
            toggles("inCall", "the call ends and its controls return to Call")
        }
        A::MuteSelf | A::UnmuteSelf => toggles("selfMuted", "the mute control's state art"),
        A::ShowVoiceWindow => window("call"),
        A::HostGameLobby => sends("LobbyHost"),
        A::LeaveGameLobby => sends("LobbyLeave"),
        A::AddServer => sends("FavouriteAdd"),
        A::RefreshServer => sends("ServersRefresh"),
        A::StartDownload => sends("TransferStart"),
        A::StopDownload => sends("TransferStop"),
        A::OpenDownload => sends("TransferOpen"),
        A::DownloadInfo => sends("TransferList"),
        A::EnterRoom | A::EnterAttachedRoom | A::JoinRoom => window("groupChat"),
        A::InviteUsersToRoom => dialog("inviteToRoom"),
        A::DeleteSelected => review("deleteSelected"),
        A::SearchFor => dialog("search"),
        A::LaunchUrl(_) => review("openLink"),
        A::StartCommunity => dialog("communityStart"),
        A::CreateCommunity => dialog("createCommunity"),
        A::JoinCommunity => dialog("joinCommunity"),
        A::OpenCommunity => window("community"),
        A::LeaveCommunity => review("leaveCommunity"),
        A::ShowSettings(_) => window("settings"),
        A::ShowShortcuts => dialog("shortcuts"),
        A::ReportBug => dialog("reportBug"),
        A::SetStatus(_) => toggles("status", "the status radio and the status text"),
        A::UseSkin(_) => toggles("skin", "every window redraws in the skin"),
        A::LogOff => review("logOff"),
        A::Quit => sends("Quit"),
        A::CopyKey => sends("CopyKey"),
        A::EditName => toggles("nameEditing", "the name field becomes editable"),
        A::OpenSelected
        | A::UploadSelected
        | A::ShowWindow
        | A::HideWindow
        | A::DialogOk
        | A::DialogCancel
        | A::EnableOverlay(_)
        | A::DisableOverlay(_)
        | A::UpdateClock
        | A::TackWindow
        | A::UntackWindow
        | A::OpenOverlayOptions
        | A::AttachedClose
        | A::BrowseBack
        | A::BrowseForward => ShowsRefusal,
    }
}
