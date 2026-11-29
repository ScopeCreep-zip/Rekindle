//! Project a validated tree into semantic flow order. Control identities and
//! their behavior stay on the same shell tree in both presentation modes.

use std::collections::BTreeMap;

use rekindle_types::dto::skin::{TileAxis, WindowLayout};
use rekindle_types::dto::skin_action::SkinAction;
use rekindle_types::dto::skin_reflow::{ReflowArt, ReflowNode, ReflowSection, SkinReflow};
use rekindle_types::dto::skin_tree::{
    NodePiece, NodePieces, NodeRole, SkinNode, SkinTree, SlotKey, WindowButtonKind,
};

use self::words::action_label;

mod words;

fn section(node: &SkinNode, inherited: ReflowSection) -> ReflowSection {
    use ReflowSection as S;
    match node.role {
        NodeRole::Drag
        | NodeRole::Logo
        | NodeRole::NameField
        | NodeRole::MenuTitle
        | NodeRole::MenuBar
        | NodeRole::StatusText
        | NodeRole::StatusList
        | NodeRole::TitleBar
        | NodeRole::ChatTitle
        | NodeRole::WindowButton(_) => S::Title,
        NodeRole::TabStrip
        | NodeRole::Tab(_)
        | NodeRole::ViewTitle(_)
        | NodeRole::Knob(_)
        | NodeRole::Lamp(_)
        | NodeRole::ConsoleLabel => S::Tabs,
        NodeRole::Views
        | NodeRole::View(_)
        | NodeRole::ColumnHeader
        | NodeRole::InfoView
        | NodeRole::Slot(SlotKey::ChatArea) => S::Content,
        NodeRole::TalkingState | NodeRole::Slot(SlotKey::TypingNotice | SlotKey::ChatEdit) => {
            S::Composer
        }
        NodeRole::ButtonBar
        | NodeRole::ButtonRow(_)
        | NodeRole::RoomName
        | NodeRole::SideRail
        | NodeRole::Slot(SlotKey::ChatSend | SlotKey::InfoviewButton) => S::Actions,
        _ if node.resize_edge().is_some() => S::Frame,
        _ if node.presses().any(|t| {
            matches!(
                t.run,
                SkinAction::Close
                    | SkinAction::Minimize
                    | SkinAction::Maximize
                    | SkinAction::Menu(_)
            )
        }) =>
        {
            S::Title
        }
        _ if inherited == S::Frame && node.interactive() => S::Actions,
        _ => inherited,
    }
}

fn label(node: &SkinNode) -> Option<String> {
    if let Some(label) = &node.label {
        return Some(label.text.clone());
    }
    match node.role {
        NodeRole::Tab(view) | NodeRole::Knob(view) => Some(view.title().to_owned()),
        NodeRole::WindowButton(button) => Some(
            match button {
                WindowButtonKind::Minimize => "Minimize",
                WindowButtonKind::Maximize => "Maximize",
                WindowButtonKind::Close => "Close",
            }
            .to_owned(),
        ),
        NodeRole::NameField => Some("Display name".to_owned()),
        NodeRole::StatusText | NodeRole::StatusList => Some("Status".to_owned()),
        NodeRole::Slot(SlotKey::ChatEdit) => Some("Message".to_owned()),
        NodeRole::Slot(SlotKey::ChatSend) => Some("Send".to_owned()),
        NodeRole::Slot(SlotKey::InfoviewButton) => Some("Info view".to_owned()),
        NodeRole::MenuTitle => super::titles::menu_of(node)
            .map(|menu| super::menu_names::title_name(&node.id, menu).to_owned()),
        _ => node
            .presses()
            .next()
            .map(|trigger| action_label(&trigger.run).to_owned()),
    }
}

struct Resources<'a> {
    base: &'a str,
    images: &'a BTreeMap<String, Vec<u8>>,
}

impl Resources<'_> {
    fn piece(&self, path: &str, width: u16, height: u16) -> Option<NodePiece> {
        let image = crate::regions::css::href(self.base, path, self.images)?;
        Some(NodePiece {
            image,
            width,
            height,
        })
    }

    fn pieces(&self, set: &NodePieces) -> Option<NodePieces> {
        set.iter()
            .map(|(&slot, piece)| {
                Some((slot, self.piece(&piece.image, piece.width, piece.height)?))
            })
            .collect()
    }

    fn art(&self, art: &rekindle_types::dto::skin_tree::NodeArt) -> Option<ReflowArt> {
        Some(ReflowArt {
            normal: self.pieces(&art.normal)?,
            states: art
                .states
                .iter()
                .map(|(&state, set)| Some((state, self.pieces(set)?)))
                .collect::<Option<_>>()?,
            refused: match &art.refused {
                Some(set) => Some(self.pieces(set)?),
                None => None,
            },
        })
    }
}

fn walk(
    nodes: &[SkinNode],
    resources: &Resources<'_>,
    inherited: ReflowSection,
    out: &mut Vec<ReflowNode>,
) -> Option<()> {
    for node in nodes {
        let section = section(node, inherited);
        out.push(ReflowNode {
            id: node.id.clone(),
            section,
            label: label(node),
            art: match node.paint_art() {
                Some(art) => Some(resources.art(art)?),
                None => None,
            },
        });
        walk(&node.children, resources, section, out)?;
    }
    Some(())
}

pub(crate) fn serve(
    tree: &SkinTree,
    layout: &WindowLayout,
    base: &str,
    images: &BTreeMap<String, Vec<u8>>,
) -> Option<SkinReflow> {
    let resources = Resources { base, images };
    let mut nodes = Vec::new();
    walk(&tree.root, &resources, ReflowSection::Frame, &mut nodes)?;
    nodes.sort_by_key(|node| node.section);
    let strips = layout
        .tiles
        .iter()
        .filter(|tile| {
            matches!(tile.x, TileAxis::Repeat { .. }) && !matches!(tile.y, TileAxis::Repeat { .. })
        })
        .map(|tile| resources.piece(&tile.image, tile.width, tile.height))
        .collect::<Option<_>>()?;
    Some(SkinReflow { nodes, strips })
}

#[cfg(test)]
#[path = "reflow_tests.rs"]
mod tests;
