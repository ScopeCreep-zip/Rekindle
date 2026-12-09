//! Plan item 15 (a): every clickable node every built-in serves, in every
//! window kind (both conversation kinds for a chat shell) and both layouts,
//! resolves to exactly one Host action whose press does something, or to
//! a typed refusal with words. Pack buttons, tabs, menu titles, links,
//! window controls and every menu item they open are covered; a node that
//! takes a press but runs nothing, a press that runs two different
//! actions, and an action the Host answers `NotBuiltYet` fail, except the
//! actions the plan assigns to open G items ([`planned_gap`], by action).
//! A reflowed window lays the same served nodes (ADR 0024): every node its
//! reflow plan places is one of them, so the authored walk covers it.

use std::collections::BTreeSet;

use rekindle_types::dto::local_search::LocalSearchScope;
use rekindle_types::dto::skin_action::{EngineMenu, SkinAction as A};
use rekindle_types::dto::skin_layout::SkinWindow;
use rekindle_types::dto::skin_run::SkinRun;
use rekindle_types::dto::skin_tree::{NodeRole, ShellNode, SkinShell};
use rekindle_types::dto::transfer::TransferTarget;

use super::actions::{map, Mapped, Selected};
use super::reads::Reads;
use super::rooms::{Room, Rooms};

/// The open G item an action is a planned gap of, by action (never by
/// pack): the pictures and videos library (E7.2 G14) and the in-game
/// overlay (E7.2 G15–G18).
fn planned_gap(action: &A) -> Option<&'static str> {
    match action {
        A::OpenSelected | A::UploadSelected | A::DeleteSelected => Some("E7.2 G14"),
        A::ShowWindow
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
        | A::BrowseForward => Some("E7.2 G15–G18"),
        _ => None,
    }
}

/// Presentation a press runs beside its action (state art, sounds,
/// animation): never the action a click resolves to.
fn presentational(action: &A) -> bool {
    matches!(
        action,
        A::SetState(_)
            | A::PlaySound(_)
            | A::Animate(_)
            | A::AnimateStop
            | A::AnimationStart { .. }
            | A::AnimationStop { .. }
    )
}

/// Roles whose press the shell itself runs (an editor, the status list, a
/// slot a Rekindle control fills): no pack action is expected.
fn shell_runs(role: NodeRole) -> bool {
    matches!(
        role,
        NodeRole::NameField
            | NodeRole::StatusText
            | NodeRole::StatusList
            | NodeRole::RoomName
            | NodeRole::Slot(_)
    )
}

/// The node's distinct press actions (its own and its parts').
fn press_actions(node: &ShellNode) -> Vec<A> {
    let mut out: Vec<A> = Vec::new();
    let parts = node
        .children
        .iter()
        .filter(|c| c.role == NodeRole::Part)
        .flat_map(|c| c.triggers.iter());
    for trigger in node.triggers.iter().chain(parts) {
        if trigger.presses() && !trigger.frame_gesture() && !out.contains(&trigger.run) {
            out.push(trigger.run.clone());
        }
    }
    // A control group's paging is the press's own art: the tab or knob
    // turns its pages beside its action, or (Combat's knob) turns two
    // groups at once as its one action.
    let paging = |a: &A| matches!(a, A::GroupPage { .. });
    let primary: Vec<A> = out
        .iter()
        .filter(|a| !presentational(a) && !paging(a))
        .cloned()
        .collect();
    match (primary.is_empty(), out.iter().find(|a| paging(a))) {
        (true, Some(page)) => vec![page.clone()],
        (true, None) => out,
        (false, _) => primary,
    }
}

fn all_nodes<'a>(nodes: &'a [ShellNode], out: &mut Vec<&'a ShellNode>) {
    for n in nodes {
        out.push(n);
        all_nodes(&n.children, out);
    }
}

/// Whether `action` pressed in a window of `shell`'s kind does something
/// or is refused with words; `Err` names why not.
fn resolves(action: &A, shell: &SkinShell, group: bool) -> Result<(), String> {
    if let A::Menu(m) | A::ContextMenu(m) = action {
        let nodes = if group {
            shell.menus.group_nodes(*m)
        } else {
            shell.menus.nodes(*m)
        };
        if nodes.is_empty() {
            return Err(format!("opens an empty {m:?} menu"));
        }
        for (id, run) in nodes.iter().flat_map(|n| n.runs()) {
            resolves(run, shell, group).map_err(|e| format!("{m:?} item {id}: {e}"))?;
        }
        return Ok(());
    }
    let transfer = (
        "att".to_owned(),
        TransferTarget::Channel {
            community: "c1".into(),
            channel_id: "ch".into(),
        },
    );
    let server = (4181, "10.0.0.1:27015".to_owned());
    let search = LocalSearchScope::Friends;
    let selected = Selected {
        friend: (!group).then_some("bobkey"),
        transfer: Some(&transfer),
        server: Some(&server),
        search: Some(&search),
        community: Some("c1"),
    };
    let reads = Reads {
        rooms: Rooms {
            selected: group.then(|| Room::Joined("g1".into())),
            ..Rooms::default()
        },
        ..Reads::default()
    };
    match map(action, selected, &reads) {
        Ok(Mapped::Run(SkinRun::NotBuiltYet { message, .. })) => match planned_gap(action) {
            Some(_) => Ok(()),
            None => Err(format!("{action:?} is a dead click: {message}")),
        },
        Ok(_) => Ok(()),
        Err(rekindle_ipc::protocol::IpcResponse::Error { message, .. }) if !message.is_empty() => {
            Ok(())
        }
        Err(other) => Err(format!("{action:?} refused without words: {other:?}")),
    }
}

/// Every problem in one served shell.
fn problems(pack: &str, shell: &SkinShell) -> Vec<String> {
    let mut out = Vec::new();
    let mut nodes = Vec::new();
    all_nodes(&shell.root, &mut nodes);
    let ids: BTreeSet<&str> = nodes.iter().map(|n| n.id.as_str()).collect();
    if let Some(reflow) = &shell.reflow {
        for placed in &reflow.nodes {
            if !ids.contains(placed.id.as_str()) {
                out.push(format!(
                    "{pack} {:?}: reflow places unknown {}",
                    shell.window, placed.id
                ));
            }
        }
    }
    let groups: &[bool] = if shell.window == SkinWindow::Chat {
        &[false, true]
    } else {
        &[false]
    };
    for node in nodes {
        if node.role == NodeRole::Part || node.disabled_reason.is_some() {
            continue;
        }
        let actions = press_actions(node);
        let clickable = node.role.input() || !actions.is_empty();
        if !clickable || shell_runs(node.role) {
            continue;
        }
        let at = format!(
            "{pack} {:?}{} {}",
            shell.window,
            shell
                .popup
                .as_ref()
                .map_or(String::new(), |p| format!(" popup {}", p.name)),
            node.id
        );
        match actions.as_slice() {
            [] => out.push(format!(
                "{at}: clickable ({:?}) but runs nothing",
                node.role
            )),
            [action] => {
                for &group in groups {
                    if let Err(e) = resolves(action, shell, group) {
                        out.push(format!("{at}{}: {e}", if group { " (group)" } else { "" }));
                    }
                }
            }
            many => out.push(format!("{at}: one press runs {many:?}")),
        }
    }
    out
}

#[test]
fn every_clickable_node_of_every_built_in_resolves() {
    let mut all = Vec::new();
    for pack in &rekindle_skin::builtin::PACKS {
        let address = blake3::hash(pack.bytes).to_hex();
        let served = rekindle_skin::serve::stylesheet(pack.bytes, address.as_str()).unwrap();
        for shell in &served.shells {
            all.extend(problems(pack.id, shell));
        }
    }
    assert!(
        all.is_empty(),
        "{} dead or ambiguous clicks:\n{}",
        all.len(),
        all.join("\n")
    );
}

/// The real-press check's chat titles (Alloy's and Simple X's Actions and
/// Help, Classic's Actions, Symbiosis's Actions): every menu title in a
/// conversation or Community window opens that window's own menu, never
/// the buddy list's Tools.
#[test]
fn every_chat_menu_title_opens_a_chat_scope_menu() {
    for pack in &rekindle_skin::builtin::PACKS {
        let address = blake3::hash(pack.bytes).to_hex();
        let served = rekindle_skin::serve::stylesheet(pack.bytes, address.as_str()).unwrap();
        for shell in served
            .shells
            .iter()
            .filter(|s| s.window != SkinWindow::Main)
        {
            let mut nodes = Vec::new();
            all_nodes(&shell.root, &mut nodes);
            for node in nodes.iter().filter(|n| n.role == NodeRole::MenuTitle) {
                let menus: Vec<EngineMenu> = node
                    .triggers
                    .iter()
                    .chain(node.children.iter().flat_map(|c| c.triggers.iter()))
                    .filter_map(|t| match t.run {
                        A::Menu(m) | A::ContextMenu(m) => Some(m),
                        _ => None,
                    })
                    .collect();
                for menu in menus {
                    for nodes in [shell.menus.nodes(menu), shell.menus.group_nodes(menu)] {
                        assert!(!nodes.is_empty(), "{} {} opens nothing", pack.id, node.id);
                        assert!(
                            nodes.iter().all(|n| !n.id().starts_with("tools.")),
                            "{} {:?} {} opens the buddy list's Tools",
                            pack.id,
                            shell.window,
                            node.id
                        );
                    }
                }
            }
        }
    }
}
