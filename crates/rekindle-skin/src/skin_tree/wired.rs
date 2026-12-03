//! The role of a tile neither name table knows, from what the pack itself
//! says the tile is and does (SKC3; ruling 3 of
//! `design-skin-catalogue-2026-11-26.md`: "component with no role: extend
//! the role table from the component's class and function"). It is asked
//! only after [`super::chat_roles::role`] and [`super::roles::role`] find
//! none, so no tile they name changes, and it reads no pack's name.

use rekindle_types::dto::skin_action::{EngineMenu, NodeTrigger, SkinAction};
use rekindle_types::dto::skin_tree::NodeRole;

use super::roles::{classless, Facts, Role};
use crate::import::tree::Node;

/// The role of a tile from its class, art, children and own `triggers`:
///
/// * a classless tile (`Class=Tile`) with no art of its own that holds
///   tiles is their container, a group (the chat title holders
///   `[UserNameBox]` `Class=Tile events=Transparent` around `UserNameText`
///   and `TypingMessage`, `[TypingMessageField]` around `TypingMessage`,
///   `[BackGround]` around its `Topbg`/`Leftbg`/… art, Carbon Fiber's
///   `TabButtonsContainer` `Class="Tile"` with its images commented out
///   around the tab buttons, a chat window's root `[Chat]` `Class=Tile`);
/// * a tile holding none whose own trigger drags the window is a drag
///   strip (`[dgbar]` `Action.lbtndown=AppDragWindow` over its bar art);
/// * a `PushButton` the pack wires a pressing trigger on, or a tile whose
///   own pressing trigger resizes the window, is a button run by that
///   trigger, as [`super::roles`] makes a grip the pack wires itself
///   (`[StateClose]` `Action.click=AppClose`, `[WndMini]`
///   `Action.click=AppMinimize`, `[Spectator]` `Action.lbtndown=
///   GroupMessage(0)`, a pack link's `AppLaunchUrl`, `[LeftResize]`
///   `Action.lbtndown=ResizeL`); a `Menu` is the same control (Xfire's
///   class for a button acting on the press: `[dgbar]`, Guild Wars UI's
///   `StatusArrow`, Mountain Dew's `[MtDewLogo]` `Class=Menu`
///   `Action.lbtndown=AppLaunchUrl(...)`, its own link, `MtDew.ini:157-168`);
/// * such a control whose press pops one of the engine's menus is that
///   menu's title, as [`super::roles`] names `FileMenu`: Xbox 360's and
///   Evolans's `[File]` `Class=Menu` `Action.lbtndown=MenuFile`
///   (`Xbox360.ini:268-271`, `EvlChat.ini:244-249`); the system menu's is
///   Xfire's X logo, served the Rekindle mark ([`super::brand`]): Xfire
///   lays its system menu on its X (the INI packs' `[TheX]`, `LOGOX`,
///   `xfire_x.gif` with `MenuSys`), as CleanX's chat `[XfireX]`
///   `Class=Menu` `Graphics.middle=graphics/xfire_x.gif`
///   `Action.lbtndown=MenuSys` (`CleanXChatSkin.ini:186-192`) and Guild
///   Wars UI's `Sysmenu` `Class="Menu"` on its `thex` image with
///   `MenuSys` (`gwcomponents.xml:609-622`);
/// * a PushButton or SkinLauncher remains a button when unwired so the
///   tree validator can refuse it;
/// * an unwired picture class or a Menu used as a picture is decor: it shows its art, or,
///   its art undefined, lays nothing (spec A8): Wolf ET's own logo
///   `[WolfETLogo]` `Class=Menu` `MouseOver=false` with no action
///   (`Wolf ET infoskin.ini:82-86`), FEAR's `[TIGraphic]` `Class=Tile`
///   naming `infoview/topinset.gif`, which the pack does not hold
///   (`FEARInfoSkin.ini:188-191`).
/// Whether a node of role `shown` keeps none of the pack's `triggers`: a slot is a box the
/// shell mounts its control into (SK17-2), so a pack's engine trigger on it (a chat popup's
/// InfoView `LaunchSkin`) is the control's; an art-less decor lays nothing to press (Combat's
/// `SystemMenu`, `combat.ini:778`, skc46t), though its resize strips keep their frame gestures
/// (Combat's `TopOuterEdge` `ResizeT`, `combat.ini:745-749`).
#[must_use]
pub fn inert(shown: NodeRole, has_art: bool, triggers: &[NodeTrigger]) -> bool {
    let decor =
        shown == NodeRole::Decor && !has_art && !triggers.iter().any(NodeTrigger::frame_gesture);
    decor || matches!(shown, NodeRole::Slot(_))
}

#[must_use]
pub fn role(f: &Facts<'_>, triggers: &[NodeTrigger]) -> Option<Role> {
    if classless(f) && !f.has_art && !f.children.is_empty() {
        return Some(Role::Shows(NodeRole::Group));
    }
    if f.children.is_empty() && triggers.iter().any(|t| t.run == SkinAction::DragWindow) {
        return Some(Role::Shows(NodeRole::Drag));
    }
    let button = f.class.is_some_and(|c| {
        ["pushbutton", "skinlauncher"]
            .iter()
            .any(|k| c.trim().eq_ignore_ascii_case(k))
    });
    let menu = f
        .class
        .is_some_and(|c| c.trim().eq_ignore_ascii_case("Menu"));
    let mut pressed = triggers.iter().filter(|t| t.presses()).map(|t| &t.run);
    if button || menu {
        match pressed.clone().find(|r| matches!(r, SkinAction::Menu(_))) {
            Some(SkinAction::Menu(EngineMenu::Sys)) => return Some(Role::Shows(NodeRole::Logo)),
            Some(_) => return Some(Role::Acts(NodeRole::MenuTitle, None)),
            None => {}
        }
    }
    let resizes = pressed.clone().any(|r| matches!(r, SkinAction::Resize(_)));
    if button || (menu && pressed.next().is_some()) || resizes {
        return Some(Role::Acts(NodeRole::Button, None));
    }
    // A tile whose component the pack never defines stays refused (rule 1).
    (f.class.is_some() && f.children.is_empty() && triggers.is_empty() && (menu || classless(f)))
        .then_some(Role::Shows(NodeRole::Decor))
}

/// The role of a `Class=Text` tile from the string its face shows, where
/// that string names one (SKC4, ruling 3: "from the component's class and
/// function"). A text's string is a resource id of the Xfire binary
/// (`strings.xml:21`) that the engine draws, so it says what the text is:
///
/// * in a chat window, the conversation's title string is the chat title:
///   StreamEngine's `[WindowTitle]` `Class=Text Text.text=ChatTitle`
///   (`chat.ini:115-122`; `groupchat.ini:121-128` `GroupChatTitle`), as
///   StealthX's `UserNameText` ([`super::chat_roles`]).
#[must_use]
pub fn text_role(f: &Facts<'_>, component: Option<&Node>, chat: bool) -> Option<Role> {
    if !f
        .class
        .is_some_and(|c| c.trim().eq_ignore_ascii_case("Text"))
    {
        return None;
    }
    let face = component?.children_named("Text").next()?;
    let string = face.text.trim().to_ascii_lowercase();
    if chat
        && matches!(
            string.as_str(),
            "chattitle" | "groupchattitle" | "usernametext"
        )
    {
        return Some(Role::Shows(NodeRole::ChatTitle));
    }
    None
}
