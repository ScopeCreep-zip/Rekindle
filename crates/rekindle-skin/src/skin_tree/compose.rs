//! The Community window's layout (plan SK17-6, `SkinWindow::Community`).
//! Xfire never drew a Community window, so the Host composes it from the
//! pack's own windows instead of drawing a generic one: the pack's room
//! window (`<GroupChatSkin>`), else its conversation window, else its buddy
//! list. No importer writes a room layout yet (SK17-2/-3 bring the
//! `GroupChatWindow` frame), so today every built-in's Community window
//! wears its chat window's frame, title strip, window buttons, borders and
//! menus: the same frame its group-chat window wears (the group chat is a
//! chat window, `windows::open_chat_window`). The shell places its
//! community panes in that tree's slots, as the group chat places its own
//! controls.
//!
//! The composition is a Host placement, like the Communities view in the
//! main tree ([`super::place::communities`]): it is never written into a
//! package, and every read of a package composes again.

use rekindle_types::dto::skin::{SkinManifest, SkinWindow};
use rekindle_types::dto::skin_tree::{Anchor, NodeRole, NodeSpan, SkinNode, SkinTree, SlotKey};

/// The windows the Community window is composed from, in order.
pub const SOURCES: [SkinWindow; 2] = [SkinWindow::Chat, SkinWindow::Main];

/// The window `m`'s Community layout is composed from: the first of
/// [`SOURCES`] it lays, `None` when it lays none.
#[must_use]
pub fn source(m: &SkinManifest) -> Option<SkinWindow> {
    SOURCES.into_iter().find(|w| m.windows.contains_key(w))
}

/// Give `m` its Community window: the chosen source's served layout, whole
/// (frame tiles, title strip, outsets, content box, minimum, tree and its
/// popups), so the Community window and the source window draw the same
/// nodes from the same art. A pack that lays its own Community window
/// keeps it. Composed from a buddy list, the buddy list's own nodes are
/// left out ([`strip_buddy_list`]).
pub fn community(m: &mut SkinManifest) {
    if m.windows.contains_key(&SkinWindow::Community) {
        return;
    }
    let Some(from) = source(m) else {
        return;
    };
    let Some(mut layout) = m.windows.get(&from).cloned() else {
        return;
    };
    if from == SkinWindow::Main {
        if let Some(tree) = layout.tree.as_mut() {
            if layout.tiles.is_empty() {
                layout.content.top = layout.content.top.saturating_sub(compact_ad_band(tree));
            }
            strip_buddy_list(tree);
        }
    }
    m.windows.insert(SkinWindow::Community, layout);
}

/// The roles only a buddy list lays (plan SK17-6, SKW2): the ad slot
/// (`AdArea`, Total Chaos's `[AdBar]`), the view tabs and dial, the views
/// and their button rows (Friends/Servers/Files/Communities), the name and
/// status fields, the InfoView and the list's column header. A Community
/// window keeps what every window of the pack wears: the frame, the title
/// strip and its window buttons, the resize grips, the menus and the
/// pack's own decor and links.
#[must_use]
pub fn buddy_list_only(role: NodeRole) -> bool {
    matches!(
        role,
        NodeRole::AdArea
            | NodeRole::TabStrip
            | NodeRole::Tab(_)
            | NodeRole::ViewTitle(_)
            | NodeRole::Knob(_)
            | NodeRole::Views
            | NodeRole::View(_)
            | NodeRole::ButtonRow(_)
            | NodeRole::NameField
            | NodeRole::StatusText
            | NodeRole::StatusList
            | NodeRole::InfoView
            | NodeRole::ColumnHeader
    )
}

/// Leaves a buddy list's own nodes and their restoration requirements
/// out of its tree.
pub fn strip_buddy_list(tree: &mut SkinTree) {
    strip_nodes(&mut tree.root);
    tree.restored_status_controls.clear();
}

/// Leaves a buddy list's own nodes out of `nodes`. The group holding the
/// views is the window's content area: its children (the views, the tab
/// strip, the expand button) become the community content ([`content`])
/// filling it. Every other buddy-list-only node keeps its box, empty, so
/// the siblings laid after it (`Anchor::After`) stay where the pack put
/// them.
fn strip_nodes(nodes: &mut [SkinNode]) {
    for n in nodes {
        if let Some(views) = n.children.iter().find(|c| c.role == NodeRole::Views) {
            n.children = vec![conversation(views)];
        } else if n.role == NodeRole::Views {
            *n = conversation(n);
        } else if buddy_list_only(n.role) || ad_frame(n) {
            empty(n);
        } else {
            strip_nodes(&mut n.children);
        }
    }
}

/// The composer's height in the content area: the chat composer every
/// chat-laid built-in serves (`SlotKey::ChatEdit`, 50 px in Symbiosis and
/// xSLIMFIRE, `community_tests::the_community_content_slot_reaches_the_composer`).
pub const COMPOSER_HEIGHT: u16 = 50;

/// Fit the conversation and composer inside the buddy list's authored aperture.
fn conversation(views: &SkinNode) -> SkinNode {
    let mut aperture = views.clone();
    empty(&mut aperture);
    aperture.children = vec![
        slot(
            format!("{}ChatArea", views.id),
            SlotKey::ChatArea,
            NodeSpan::Stretch {
                start: 0,
                end: COMPOSER_HEIGHT.cast_signed(),
            },
            views.z,
        ),
        slot(
            format!("{}ChatEdit", views.id),
            SlotKey::ChatEdit,
            NodeSpan::Fixed {
                at: Anchor::End(0),
                size: COMPOSER_HEIGHT,
            },
            views.z,
        ),
    ];
    aperture
}

/// Remove a dedicated full-width ad row from a tree-built frame. A root
/// crossing that row prevents closing the gap because it shares the frame.
fn compact_ad_band(tree: &mut SkinTree) -> u16 {
    let Some((start, size)) = tree.root.iter().find_map(|node| match (&node.x, &node.y) {
        (
            NodeSpan::Stretch { start: 0, end: 0 },
            NodeSpan::Fixed {
                at: Anchor::Start(start),
                size,
            },
        ) if node.role == NodeRole::AdArea || ad_frame(node) => Some((*start, *size)),
        _ => None,
    }) else {
        return 0;
    };
    let end = start.saturating_add_unsigned(size);
    let overlaps = tree
        .root
        .iter()
        .filter(|n| n.role != NodeRole::AdArea && !ad_frame(n))
        .any(|node| match node.y {
            NodeSpan::Fixed {
                at: Anchor::Start(top),
                size,
            } => top < end && top.saturating_add_unsigned(size) > start,
            NodeSpan::Stretch { start, .. } => start < end,
            NodeSpan::Fixed {
                at: Anchor::End(_), ..
            } => false,
            _ => true,
        });
    if overlaps {
        return 0;
    }
    for node in &mut tree.root {
        match &mut node.y {
            NodeSpan::Fixed {
                at: Anchor::Start(top),
                ..
            }
            | NodeSpan::Stretch { start: top, .. }
                if *top >= end =>
            {
                *top = top.saturating_sub_unsigned(size);
            }
            _ => {}
        }
    }
    size
}

pub(super) fn slot(id: String, key: SlotKey, y: NodeSpan, z: i16) -> SkinNode {
    SkinNode {
        id,
        role: NodeRole::Slot(key),
        x: NodeSpan::Stretch { start: 0, end: 0 },
        y,
        z,
        art: None,
        text: None,
        label: None,
        title_art: None,
        inset: None,
        target: None,
        fit: None,
        shows_with: None,
        control_group: None,
        triggers: Vec::new(),
        children: Vec::new(),
        disabled_by: None,
    }
}

/// Whether `n` is the ad's frame: art or a group holding only the ad
/// (StealthX's `AdArea` around its `AdView`, Total Chaos's `AdBar`), which
/// goes with the ad.
fn ad_frame(n: &SkinNode) -> bool {
    matches!(n.role, NodeRole::Decor | NodeRole::Group)
        && matches!(n.children.as_slice(), [only] if only.role == NodeRole::AdArea)
}

fn empty(n: &mut SkinNode) {
    n.role = NodeRole::Group;
    n.art = None;
    n.text = None;
    n.label = None;
    n.inset = None;
    n.target = None;
    n.fit = None;
    n.shows_with = None;
    n.control_group = None;
    n.triggers.clear();
    n.children.clear();
}
