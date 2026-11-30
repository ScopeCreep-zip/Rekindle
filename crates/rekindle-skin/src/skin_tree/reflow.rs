//! Project a validated tree into semantic flow order. Control identities and
//! their behavior stay on the same shell tree in both presentation modes.

use std::collections::BTreeMap;

use rekindle_types::dto::skin_action::{NodeTrigger, SkinAction};
use rekindle_types::dto::skin_reflow::{
    ReflowArt, ReflowNode, ReflowSection, ReflowShow, SkinReflow,
};
use rekindle_types::dto::skin_tree::{
    NodeArt, NodePiece, NodePieces, NodeRole, SkinNode, SkinTree, SlotKey, WindowButtonKind,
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
        NodeRole::TalkingState
        | NodeRole::Slot(SlotKey::TypingNotice | SlotKey::ChatEdit | SlotKey::ChatSend) => {
            S::Composer
        }
        NodeRole::ButtonBar
        | NodeRole::ButtonRow(_)
        | NodeRole::RoomName
        | NodeRole::SideRail
        | NodeRole::Slot(SlotKey::InfoviewButton) => S::Actions,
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
    if let Some(popup) = node
        .presses()
        .find(|trigger| matches!(trigger.run, SkinAction::LaunchPopup(_)))
    {
        return Some(action_label(&popup.run).to_owned());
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

/// Compact art must be a complete image in every state. In particular a
/// sliced control has words or chrome spread across its pieces.
fn icon_piece(set: &NodePieces) -> Option<&NodePiece> {
    let piece = set.values().next()?;
    (set.len() == 1 && (1..=48).contains(&piece.width) && (1..=48).contains(&piece.height))
        .then_some(piece)
}

impl Resources<'_> {
    fn piece(&self, piece: &NodePiece) -> Option<NodePiece> {
        let image = crate::regions::css::href(self.base, &piece.image, self.images)?;
        Some(NodePiece {
            image,
            ..piece.clone()
        })
    }

    fn icon(&self, art: &NodeArt) -> Option<ReflowArt> {
        Some(ReflowArt {
            normal: self.piece(icon_piece(&art.normal)?)?,
            states: art
                .states
                .iter()
                .map(|(&state, set)| Some((state, self.piece(icon_piece(set)?)?)))
                .collect::<Option<_>>()?,
            refused: match &art.refused {
                Some(set) => Some(self.piece(icon_piece(set)?)?),
                None => None,
            },
        })
    }
}

fn show(
    node: &SkinNode,
    resources: &Resources<'_>,
    parent: Option<NodeRole>,
) -> (ReflowShow, Option<String>, Option<ReflowArt>) {
    use NodeRole as R;
    use ReflowShow as S;
    let mount = matches!(
        node.role,
        R::Slot(_)
            | R::View(_)
            | R::Views
            | R::InfoView
            | R::NameField
            | R::StatusText
            | R::ChatTitle
            | R::Drag
    ) || node.resize_edge().is_some();
    if mount {
        return (S::Mount, None, None);
    }
    // A branded glyph is already supplied by the node's validated label.
    if node
        .label
        .as_ref()
        .is_some_and(|label| label.glyph.is_some())
    {
        return (S::Icon, label(node), None);
    }
    // Prefer words to bitmap text. A window caption button can use its
    // complete, bounded icon, with the Host's words as its accessible name.
    let indicator = matches!(node.role, R::Lamp(_) | R::TalkingState)
        || (node.role == R::Part && matches!(parent, Some(R::Lamp(_) | R::TalkingState)));
    if (indicator || matches!(node.role, R::WindowButton(_) | R::StatusList))
        && node.label.is_none()
    {
        if let Some(icon) = node.paint_art().and_then(|art| resources.icon(art)) {
            return (S::Icon, label(node), Some(icon));
        }
    }
    let control = node.interactive() || node.triggers.iter().any(NodeTrigger::presses);
    if control || node.label.is_some() {
        return (S::Text, label(node), None);
    }
    if !node.children.is_empty() {
        return (S::Group, None, None);
    }
    (S::None, None, None)
}

fn walk(
    nodes: &[SkinNode],
    resources: &Resources<'_>,
    inherited: ReflowSection,
    parent: Option<NodeRole>,
    out: &mut Vec<ReflowNode>,
) {
    for node in nodes {
        let section = section(node, inherited);
        let (show, label, art) = show(node, resources, parent);
        out.push(ReflowNode {
            id: node.id.clone(),
            section,
            show,
            label,
            art,
        });
        walk(&node.children, resources, section, Some(node.role), out);
    }
}

pub(crate) fn serve(tree: &SkinTree, base: &str, images: &BTreeMap<String, Vec<u8>>) -> SkinReflow {
    let resources = Resources { base, images };
    let mut nodes = Vec::new();
    walk(
        &tree.root,
        &resources,
        ReflowSection::Frame,
        None,
        &mut nodes,
    );
    nodes.sort_by_key(|node| node.section);
    SkinReflow { nodes }
}

#[cfg(test)]
#[path = "reflow_tests.rs"]
mod tests;
