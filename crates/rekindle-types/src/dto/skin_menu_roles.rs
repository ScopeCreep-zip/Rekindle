//! Each window's menus, from Xfire's own menu resources
//! (`xfire_lang_us.dll` `RT_MENU`, menu audit §3): 111 for the buddy list
//! (Xfire → Activity Report, Always on Top | Log Off, Close | Exit; Tools →
//! Add Friend ▸, Options… | Launch ▸ | Skin ▸, Theme ▸; Help → Contents… |
//! About), 1233 for a conversation (XFire → Always on Top | Close; Actions
//! → …; Help → Contents…), 420 for a room (Actions → Admin ▸, Invite
//! Friends to Room…, Enable Voicechat, Mute Microphone, Host Game Lobby…,
//! View Chat Log), and the room shape for a Community (§4). Rekindle's
//! names replace Xfire's where the original was branded; an item exists
//! only for a reviewed Host action.

use super::skin_action::{
    Capability, EngineMenu, EngineView, PackUrl, SkinAction as A, SkinSettingsTab,
};
use super::skin_menu_node::{live, MenuNode, MenuNodeBase, MenuRadioOption, TargetKind};
use crate::presence::SessionStatus;

/// The window a menu is scoped to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope {
    /// The buddy list (resource 111).
    Main,
    /// A direct conversation (resource 1233).
    Chat,
    /// A group conversation, Xfire's room (resource 420).
    GroupChat,
    /// A Community window (the room and clan shape).
    Community,
}

fn base(id: &str, label: &str) -> MenuNodeBase {
    MenuNodeBase {
        id: id.to_owned(),
        label: label.to_owned(),
        refusal: None,
        danger: false,
        target: None,
        acts_on: None,
        needs: None,
    }
}

/// A plain command.
fn act(id: &str, label: &str, run: A) -> MenuNode {
    MenuNode::Action {
        base: base(id, label),
        run,
    }
}

/// A command on `target`, refused while `needs` is.
fn on(id: &str, label: &str, run: A, target: TargetKind, needs: Option<Capability>) -> MenuNode {
    MenuNode::Action {
        base: MenuNodeBase {
            acts_on: Some(target),
            needs,
            ..base(id, label)
        },
        run,
    }
}

fn danger(node: MenuNode) -> MenuNode {
    match node {
        MenuNode::Action { mut base, run } => {
            base.danger = true;
            MenuNode::Action { base, run }
        }
        other => other,
    }
}

fn sep(id: &str) -> MenuNode {
    MenuNode::Separator { id: id.to_owned() }
}

fn cascade(id: &str, label: &str, items: Vec<MenuNode>) -> MenuNode {
    MenuNode::Submenu {
        base: base(id, label),
        items,
    }
}

/// The window's own commands (the system menu, the session menus' Always
/// on Top | Close): Always on Top, then the frame commands a window button
/// does not already own.
fn window(prefix: &str) -> Vec<MenuNode> {
    vec![
        MenuNode::Checkbox {
            base: MenuNodeBase {
                acts_on: Some(TargetKind::Window),
                ..base(
                    &format!("{prefix}.{}", live::ALWAYS_ON_TOP),
                    "Always on Top",
                )
            },
            checked: false,
            run: A::AlwaysOnTop,
        },
        sep(&format!("{prefix}.sep.frame")),
        act(&format!("{prefix}.minimize"), "Minimize", A::Minimize),
        sep(&format!("{prefix}.sep.close")),
        act(&format!("{prefix}.close"), "Close", A::Close),
    ]
}

/// The presence choice (resource 207's Status menu): one radio group whose
/// selection is our status.
fn status(prefix: &str) -> Vec<MenuNode> {
    let option = |value: &str, label: &str, s: SessionStatus| MenuRadioOption {
        base: base(&format!("{prefix}.{value}"), label),
        value: value.to_owned(),
        run: A::SetStatus(s),
    };
    vec![MenuNode::RadioGroup {
        id: live::STATUS.to_owned(),
        label: "Status".to_owned(),
        selected: None,
        options: vec![
            option("online", "Online", SessionStatus::Online),
            option("away", "Away", SessionStatus::Away),
            option("busy", "Busy", SessionStatus::Busy),
            option("invisible", "Appear Offline", SessionStatus::Invisible),
        ],
        refusal: None,
    }]
}

/// Help (Contents… | About), with the pack's own link when it has one.
fn help(prefix: &str, pack: &str, site: Option<&PackUrl>) -> Vec<MenuNode> {
    let mut nodes = vec![
        act(
            &format!("{prefix}.contents"),
            "Contents…",
            A::ShowView(EngineView::Help),
        ),
        act(
            &format!("{prefix}.reportBug"),
            "Report a Bug…",
            A::ReportBug,
        ),
    ];
    if let Some(site) = site {
        nodes.push(sep(&format!("{prefix}.sep.site")));
        nodes.push(act(
            &format!("{prefix}.site"),
            &format!("{pack} website"),
            A::LaunchUrl(site.clone()),
        ));
    }
    nodes.push(sep(&format!("{prefix}.sep.about")));
    nodes.push(act(
        &format!("{prefix}.about"),
        "About Rekindle",
        A::ShowSettings(SkinSettingsTab::About),
    ));
    nodes
}

/// The buddy list's Rekindle menu (111 "Xfire"): the inbox (Xfire's
/// Activity Report), the session, and Exit.
fn main_file() -> Vec<MenuNode> {
    vec![
        act("file.notifications", "Notifications", A::OpenNotifications),
        sep("file.sep.session"),
        act("file.logOff", "Log Off", A::LogOff),
        act("file.close", "Close", A::Close),
        sep("file.sep.exit"),
        danger(act("file.exit", "Exit", A::Quit)),
    ]
}

/// The buddy list's Tools (111): adding people, the rooms Communities
/// stand in for, Options, the skin choice, and the group call.
fn main_tools() -> Vec<MenuNode> {
    vec![
        on(
            "tools.addFriend",
            "Add Friend…",
            A::AddFriend,
            TargetKind::Window,
            Some(Capability::AddFriend),
        ),
        act("tools.newChat", "New Chat…", A::NewChat),
        act("tools.newGroup", "New Group…", A::NewGroup),
        cascade(
            "tools.communities",
            "Communities",
            vec![
                act(
                    "tools.communities.create",
                    "Create Community…",
                    A::CreateCommunity,
                ),
                act(
                    "tools.communities.join",
                    "Join Community…",
                    A::JoinCommunity,
                ),
            ],
        ),
        sep("tools.sep.options"),
        act(
            "tools.options",
            "Options…",
            A::ShowSettings(SkinSettingsTab::Application),
        ),
        act(
            "tools.profile",
            "Profile…",
            A::ShowSettings(SkinSettingsTab::Profile),
        ),
        act(
            "tools.privacy",
            "Privacy…",
            A::ShowSettings(SkinSettingsTab::Privacy),
        ),
        act(
            "tools.audio",
            "Audio…",
            A::ShowSettings(SkinSettingsTab::Audio),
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
                    "Manage Skins…",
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

/// A conversation's session menu (1233 "XFire"): its log, then the
/// window's commands the window menu does not hold.
fn chat_file(prefix: &str) -> Vec<MenuNode> {
    let mut nodes = vec![act(
        &format!("{prefix}.log"),
        "View Chat Log…",
        A::SearchFor,
    )];
    nodes.push(sep(&format!("{prefix}.sep.window")));
    nodes.extend(window(prefix));
    nodes
}

/// A Community window's session menu: leaving the community, then the
/// window's commands the window menu does not hold.
fn community_file(prefix: &str) -> Vec<MenuNode> {
    let mut nodes = vec![danger(on(
        &format!("{prefix}.leave"),
        "Leave Community",
        A::LeaveCommunity,
        TargetKind::Community,
        Some(Capability::LeaveCommunity),
    ))];
    nodes.push(sep(&format!("{prefix}.sep.window")));
    nodes.extend(window(prefix));
    nodes
}

/// A direct conversation's Actions (1233): call, game and profile
/// commands on the peer, the voice commands, and inviting more people.
fn chat_actions(prefix: &str) -> Vec<MenuNode> {
    let peer = |id: &str, label: &str, run: A, needs: Option<Capability>| {
        on(
            &format!("{prefix}.{id}"),
            label,
            run,
            TargetKind::Friend,
            needs,
        )
    };
    vec![
        peer(
            "call",
            "Call",
            A::HostVoiceChat,
            Some(Capability::HostVoiceChat),
        ),
        peer(
            "videoCall",
            "Video Call",
            A::VideoChat,
            Some(Capability::HostVoiceChat),
        ),
        cascade(
            &format!("{prefix}.voice"),
            "Voice",
            vec![
                peer(
                    "voice.answer",
                    "Answer Call",
                    A::VoiceChat,
                    Some(Capability::VoiceChat),
                ),
                peer(
                    "voice.cancel",
                    "Cancel Call",
                    A::CancelVoiceChat,
                    Some(Capability::CancelVoiceChat),
                ),
                peer(
                    "voice.end",
                    "End Call",
                    A::EndVoiceChat,
                    Some(Capability::LeaveVoiceChat),
                ),
                sep(&format!("{prefix}.voice.sep.mute")),
                peer(
                    "voice.mute",
                    "Mute Microphone",
                    A::MuteSelf,
                    Some(Capability::MuteSelf),
                ),
                peer(
                    "voice.unmute",
                    "Unmute Microphone",
                    A::UnmuteSelf,
                    Some(Capability::UnmuteSelf),
                ),
            ],
        ),
        sep(&format!("{prefix}.sep.game")),
        peer(
            "joinGame",
            "Join Game",
            A::JoinFriend,
            Some(Capability::Join),
        ),
        peer("gameInvite", "Invite to Game…", A::ShowGameInvite, None),
        peer(
            "invite",
            "Invite More People…",
            A::NewRoom,
            Some(Capability::CreateRoom),
        ),
        sep(&format!("{prefix}.sep.peer")),
        peer(
            "profile",
            "View Profile",
            A::ProfileFriend,
            Some(Capability::Profile),
        ),
        peer("safety", "Safety Number…", A::ShowSafetyNumber, None),
    ]
}

/// A group conversation's Actions (420): inviting, the room's call, its
/// game lobby, and leaving the group (distinct from leaving its call).
fn group_actions(prefix: &str) -> Vec<MenuNode> {
    let group = |id: &str, label: &str, run: A, needs: Option<Capability>| {
        on(
            &format!("{prefix}.{id}"),
            label,
            run,
            TargetKind::Group,
            needs,
        )
    };
    vec![
        group(
            "invite",
            "Invite Friends to Room…",
            A::InviteUsersToRoom,
            None,
        ),
        sep(&format!("{prefix}.sep.voice")),
        group(
            "startCall",
            "Start Group Call",
            A::HostGroupVoiceChat,
            Some(Capability::HostVoiceChat),
        ),
        group(
            "joinCall",
            "Join Group Call",
            A::GroupVoiceChat,
            Some(Capability::VoiceChat),
        ),
        group(
            "leaveCall",
            "Leave Call",
            A::LeaveGroupVoiceChat,
            Some(Capability::LeaveVoiceChat),
        ),
        group(
            "mute",
            "Mute Microphone",
            A::MuteSelf,
            Some(Capability::MuteSelf),
        ),
        group(
            "unmute",
            "Unmute Microphone",
            A::UnmuteSelf,
            Some(Capability::UnmuteSelf),
        ),
        sep(&format!("{prefix}.sep.lobby")),
        cascade(
            &format!("{prefix}.lobby"),
            "Game Lobby",
            vec![
                group(
                    "lobby.host",
                    "Host Game Lobby…",
                    A::HostGameLobby,
                    Some(Capability::HostGameLobby),
                ),
                group(
                    "lobby.join",
                    "Join Lobby",
                    A::JoinGameLobby,
                    Some(Capability::JoinGameLobby),
                ),
                group(
                    "lobby.launch",
                    "Launch Game",
                    A::LaunchGameLobby,
                    Some(Capability::LaunchGameLobby),
                ),
                group(
                    "lobby.leave",
                    "Leave Lobby",
                    A::LeaveGameLobby,
                    Some(Capability::LeaveGameLobby),
                ),
            ],
        ),
        sep(&format!("{prefix}.sep.leave")),
        danger(group(
            "leaveGroup",
            "Leave Group",
            A::DeleteSelected,
            Some(Capability::DeleteSelected),
        )),
    ]
}

/// A Community window's Actions (the room shape): its voice channel, its
/// server, its info, and leaving it.
fn community_actions(prefix: &str) -> Vec<MenuNode> {
    let here = |id: &str, label: &str, run: A, needs: Option<Capability>| {
        on(
            &format!("{prefix}.{id}"),
            label,
            run,
            TargetKind::Community,
            needs,
        )
    };
    vec![
        here(
            "joinVoice",
            "Join Voice",
            A::VoiceChat,
            Some(Capability::VoiceChat),
        ),
        here(
            "leaveVoice",
            "Leave Voice",
            A::LeaveVoiceChat,
            Some(Capability::LeaveVoiceChat),
        ),
        here(
            "mute",
            "Mute Microphone",
            A::MuteSelf,
            Some(Capability::MuteSelf),
        ),
        here(
            "unmute",
            "Unmute Microphone",
            A::UnmuteSelf,
            Some(Capability::UnmuteSelf),
        ),
        sep(&format!("{prefix}.sep.server")),
        here(
            "joinServer",
            "Join Server",
            A::JoinGameLobby,
            Some(Capability::Join),
        ),
        here(
            "info",
            "Community Info",
            A::ProfileFriend,
            Some(Capability::Profile),
        ),
    ]
}

/// The menu `menu` is in a window of `scope`: the engine's names for one
/// menu (a group window's `GCSystem` is the window menu, `CWHelp` and
/// `GCHelp` are Help, and a conversation's Tools and Actions titles are its
/// Actions menu) serve one tree, never two halves of it.
pub(crate) fn canonical(scope: Scope, menu: EngineMenu) -> EngineMenu {
    use EngineMenu as M;
    match (scope, menu) {
        (_, M::Sys | M::GcSystem) => M::Sys,
        (_, M::Help | M::CwHelp | M::GcHelp) => M::Help,
        (Scope::Main, M::Tool | M::CwActions | M::GcActions) => M::Tool,
        (_, M::Tool | M::CwActions | M::GcActions) => M::CwActions,
        (_, other) => other,
    }
}

/// The tree of `menu` in a window of `scope` showing `pack` (link `site`).
pub(crate) fn menu_for(
    scope: Scope,
    menu: EngineMenu,
    pack: &str,
    site: Option<&PackUrl>,
) -> Vec<MenuNode> {
    use EngineMenu as M;
    use Scope as S;
    match (scope, menu) {
        (_, M::Status) => status("status"),
        (_, M::Sys | M::GcSystem) => window("sys"),
        (S::Main, M::File) => main_file(),
        (S::Main, M::Tool) => main_tools(),
        (S::Main, M::Help | M::CwHelp | M::GcHelp) => help("help", pack, site),
        // The main window opens no conversation menu: a pack's Actions
        // title there is the Tools menu's place (Symbiosis's shared
        // `ActionsMenu` component runs `MenuTool`).
        (S::Main, M::CwActions | M::GcActions) => main_tools(),
        (S::Chat | S::GroupChat, M::File) => chat_file("file"),
        (S::Community, M::File) => community_file("file"),
        (S::Chat | S::GroupChat | S::Community, M::Help | M::CwHelp | M::GcHelp) => {
            help("help", pack, site)
        }
        // A conversation's Tools title (Onyx's `ChatToolsMenuText`) and its
        // Actions title (Symbiosis's `ActionsMenu` running `MenuTool`) are
        // the window's Actions menu.
        (S::Chat, M::Tool | M::CwActions | M::GcActions) => chat_actions("actions"),
        (S::GroupChat, M::Tool | M::CwActions | M::GcActions) => group_actions("actions"),
        (S::Community, M::Tool | M::CwActions | M::GcActions) => community_actions("actions"),
    }
}
