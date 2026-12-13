use std::collections::BTreeMap;

use rekindle_types::dto::skin::PopupLayout;
use rekindle_types::dto::skin_action::{EngineView, SkinAction};
use rekindle_types::dto::skin_reflow::{ReflowNode, ReflowShow};
use rekindle_types::dto::skin_tree::{NodeRole, SkinNode, SkinTree};

use super::{by_id, presses};

pub(super) fn action_label(action: &SkinAction) -> &'static str {
    use SkinAction as A;
    match action {
        A::Menu(menu) | A::ContextMenu(menu) => menu.title().ours,
        A::DragWindow => "Move window",
        A::Minimize => "Minimize",
        A::Maximize => "Maximize",
        A::Close => "Close",
        A::Resize(_) => "Resize window",
        A::GroupPage { .. } => "Switch page",
        A::AnimationStart { .. } => "Start animation",
        A::AnimationStop { .. } => "Stop animation",
        A::OpenNotifications | A::ShowView(EngineView::Notifications) => "Open notifications",
        A::ShowView(_) => "Switch view",
        A::ShowTile(_) => "Show tile",
        A::HideTile(_) => "Hide tile",
        A::LaunchPopup(_) => "Open panel",
        A::Animate(_) => "Animate",
        A::AnimateStop => "Animate stop",
        A::SetState(_) => "Set state",
        A::AddFriend => "Add friend",
        A::ChatFriend => "Chat friend",
        A::ProfileFriend => "Profile friend",
        A::ViewProfile => "View profile",
        A::JoinFriend => "Join friend’s game",
        A::SendMessage => "Send message",
        A::VoiceChat => "Voice chat",
        A::HostVoiceChat => "Host voice chat",
        A::LeaveVoiceChat => "Leave voice chat",
        A::GroupVoiceChat => "Group voice chat",
        A::HostGroupVoiceChat => "Host group voice chat",
        A::LeaveGroupVoiceChat => "Leave group voice chat",
        A::CancelVoiceChat => "Cancel voice chat",
        A::EndVoiceChat => "End voice chat",
        A::MuteSelf => "Mute self",
        A::UnmuteSelf => "Unmute self",
        A::ShowVoiceWindow => "Show voice window",
        A::HostGameLobby => "Host game lobby",
        A::JoinGameLobby => "Join game lobby",
        A::LeaveGameLobby => "Leave game lobby",
        A::LaunchGameLobby => "Launch game lobby",
        A::AddServer => "Add server",
        A::RefreshServer => "Refresh server",
        A::StartDownload => "Start download",
        A::StopDownload => "Stop download",
        A::OpenDownload => "Open download",
        A::DownloadInfo => "Download info",
        A::NewRoom => "New room",
        A::CreateRoom => "Create room",
        A::EnterRoom => "Enter room",
        A::EnterAttachedRoom => "Enter attached room",
        A::JoinRoom => "Join room",
        A::InviteUsersToRoom => "Invite users to room",
        A::DeleteSelected => "Delete selected",
        A::OpenSelected => "Open selected",
        A::UploadSelected => "Upload selected",
        A::SearchFor => "Search for",
        A::LaunchUrl(_) => "Open skin website",
        A::PlaySound(_) => "Play sound",
        A::ShowWindow => "Show window",
        A::HideWindow => "Hide window",
        A::DialogOk => "OK",
        A::DialogCancel => "Dialog cancel",
        A::EnableOverlay(_) => "Enable overlay",
        A::DisableOverlay(_) => "Disable overlay",
        A::UpdateClock => "Update clock",
        A::TackWindow => "Tack window",
        A::UntackWindow => "Untack window",
        A::OpenOverlayOptions => "Open overlay options",
        A::AttachedClose => "Attached close",
        A::BrowseBack => "Browse back",
        A::BrowseForward => "Browse forward",
        A::NewChat => "New chat",
        A::NewGroup => "New group",
        A::CreateCommunity => "Create community",
        A::JoinCommunity => "Join community",
        A::ShowSettings(_) => "Show settings",
        A::ShowShortcuts => "Show shortcuts",
        A::ReportBug => "Report bug",
        A::SetStatus(_) => "Set status",
        A::LogOff => "Log out",
        A::Quit => "Quit",
        A::CopyKey => "Copy key",
        A::EditName => "Edit name",
        A::ShowSafetyNumber => "Show safety number",
        A::ShowGameInvite => "Game invite",
        A::VideoChat => "Video chat",
        A::OpenCommunity => "Open community",
        A::LeaveCommunity => "Leave community",
        A::StartCommunity => "Start community",
    }
}

/// A control that opens one of the window's popups, with no words of its
/// own, is named for what the popup is: "Info view" for one holding the
/// Infoview (every pack's info panel: Symbiosis's `MainInfoViewPopup`,
/// Onyx's `InfoPopup`, Alloy's `Infoskin`, Combat's `CombatInfoSkin`),
/// "Menu" for a rail of the pack's controls (StealthX's `MainMenuPopup`
/// and `ChatMenuPopup`), never the action's generic words.
pub(super) fn popup_words(
    tree: &SkinTree,
    popups: &BTreeMap<String, PopupLayout>,
    nodes: &mut [ReflowNode],
) {
    let by_id = by_id(&tree.root);
    for r in nodes.iter_mut() {
        let Some(n) = by_id.get(r.id.as_str()) else {
            continue;
        };
        if n.label.is_some() || r.label.is_none() {
            continue;
        }
        let Some(popup) = n.presses().find_map(|t| match &t.run {
            SkinAction::LaunchPopup(p) => popups.get(&p.popup),
            _ => None,
        }) else {
            continue;
        };
        let info = popup
            .tree
            .root
            .iter()
            .flat_map(crate::skin_tree::text_top::subtree)
            .any(|x| x.role == NodeRole::InfoView);
        r.label = Some(if info { "Info view" } else { "Menu" }.to_owned());
    }
}

/// The same words, case and space aside.
fn same_words(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// A pack draws a control's words as text layers of their own: Classic's
/// and Combat's `<Menu>Text` over the pressable `<Menu>`, xSLIMFIRE's
/// `<Menu>Text` and its shadow `<Menu>TextT`. Authored, the layers lie on
/// the control; in flow each would be drawn again beside it. A node that
/// runs nothing on a press, whose words are a pressed control's and whose
/// box meets that control's (at the large window), is omitted: the control
/// shows the words. A layer that holds nodes of its own (Classic's
/// `TabNormalText` caption over its `TabNormalButton` tab) keeps its place
/// as a group without words: an omitted node takes its subtree with it, and
/// the tabs vanished (Linux skc45).
pub(super) fn text_layers(tree: &SkinTree, nodes: &mut [ReflowNode]) {
    let boxes: BTreeMap<&str, ([i32; 4], &SkinNode)> = tree
        .boxes(
            crate::skin_tree::chat_slots::LARGE.0,
            crate::skin_tree::chat_slots::LARGE.1,
        )
        .into_iter()
        .map(|(n, b)| (n.id.as_str(), (b, n)))
        .collect();
    let controls: Vec<([i32; 4], String)> = nodes
        .iter()
        .filter_map(|r| {
            let (b, n) = boxes.get(r.id.as_str())?;
            // A cover draws no words: the title it presses through stays.
            (presses(n) && !matches!(r.show, ReflowShow::Mount | ReflowShow::Cover))
                .then(|| Some((*b, r.label.clone()?)))
                .flatten()
        })
        .collect();
    for r in nodes.iter_mut() {
        let Some((b, n)) = boxes.get(r.id.as_str()) else {
            continue;
        };
        if presses(n) || r.show != ReflowShow::Text {
            continue;
        }
        let Some(words) = r.label.as_deref() else {
            continue;
        };
        if controls
            .iter()
            .any(|(c, w)| same_words(w, words) && crate::skin_tree::validate::overlap(*b, *c))
        {
            r.show = if n.children.is_empty() {
                ReflowShow::None
            } else {
                ReflowShow::Group
            };
            r.label = None;
        }
    }
}
