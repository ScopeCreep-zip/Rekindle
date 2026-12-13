//! Give the direct chat's status row room beside the authored menus where
//! the pack has a clear strip there. The slot is empty in a group chat.

use rekindle_types::dto::skin::{SkinWindow, WindowLayout};
use rekindle_types::dto::skin_tree::{Anchor, NodeRole, NodeSpan, SkinNode, SlotKey};

use super::{chat_slots::LARGE, target, validate::overlap};

const WIDTH: u16 = 224;
const HEIGHT: u16 = 26;
const RIGHT_GAP: i16 = 4;
const ID: &str = "rekindle-direct-chat-toolbar";

pub(crate) fn place(layout: &mut WindowLayout) {
    let Some((width, height)) = crate::shape::authored_minimum(SkinWindow::Chat, layout) else {
        return;
    };
    let Some(tree) = &mut layout.tree else { return };
    if tree
        .boxes(i32::from(width), i32::from(height))
        .iter()
        .any(|(node, _)| node.id == ID)
    {
        return;
    }
    let Some(menu) = tree.root.iter().find(|node| node.role == NodeRole::MenuBar) else {
        return;
    };
    let (
        NodeSpan::Stretch { end, .. },
        NodeSpan::Fixed {
            at: Anchor::Start(top),
            size,
        },
    ) = (&menu.x, &menu.y)
    else {
        return;
    };
    let bottom = top.saturating_add_unsigned(*size);
    let mut toolbar = super::compose::slot(
        ID.to_owned(),
        SlotKey::DirectChatToolbar,
        NodeSpan::Fixed {
            at: Anchor::Start(bottom.saturating_sub_unsigned(HEIGHT)),
            size: HEIGHT,
        },
        menu.z.saturating_add(1),
    );
    toolbar.x = NodeSpan::Fixed {
        at: Anchor::End(end.saturating_add(RIGHT_GAP)),
        size: WIDTH,
    };
    tree.root.push(toolbar);
    if [(i32::from(width), i32::from(height)), LARGE]
        .into_iter()
        .any(|(w, h)| !fits(&tree.boxes(w, h), w, h))
    {
        tree.root.pop();
    }
}

fn fits(boxes: &[(&SkinNode, [i32; 4])], width: i32, height: i32) -> bool {
    let Some((_, area @ [x, y, w, h])) = boxes.iter().find(|(node, _)| node.id == ID) else {
        return false;
    };
    *x >= 0
        && *y >= 0
        && x + w <= width
        && y + h <= height
        && boxes.iter().all(|(node, bounds)| {
            if node.id == ID || node.frame_node() || node.role == NodeRole::MenuBar {
                return true;
            }
            let occupies = node.interactive()
                || node.art.is_some() && node.role == NodeRole::Part
                || matches!(
                    node.role,
                    NodeRole::Slot(_) | NodeRole::ChatTitle | NodeRole::TalkingState
                );
            let occupied = node.target.map_or(*bounds, |t| target::outer(*bounds, t));
            !occupies || !overlap(*area, occupied)
        })
}

#[cfg(test)]
#[path = "direct_chat_toolbar_tests.rs"]
mod tests;
