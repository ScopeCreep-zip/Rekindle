//! Project a validated tree into semantic flow order. Control identities and
//! their behavior stay on the same shell tree in both presentation modes.

use std::collections::BTreeMap;

use rekindle_types::dto::skin::PopupLayout;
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

/// A window caption control: the pack's title button (`WindowButton`) or
/// a button whose first press minimizes, maximizes or closes the window
/// (the buddy lists' `Minimize`, `Close`, `CloseBox`, StealthX's `WndMin`).
fn window_control(node: &SkinNode) -> bool {
    matches!(node.role, NodeRole::WindowButton(_))
        || (node.role == NodeRole::Button
            && node.presses().next().is_some_and(|t| {
                matches!(
                    t.run,
                    SkinAction::Minimize | SkinAction::Maximize | SkinAction::Close
                )
            }))
}

fn show(
    node: &SkinNode,
    resources: &Resources<'_>,
    parent: Option<NodeRole>,
    parent_show: Option<ReflowShow>,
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
    // A part's presses are its parent's (`SkinNode::presses`): Classic's
    // `FileMenu` is the press region of the `XfireMenuText` title that
    // opens the menu. Where the parent is drawn as the control, it is the
    // control in flow, drawn once; otherwise the part is drawn itself.
    if node.role == R::Part
        && matches!(parent_show, Some(S::Text | S::Icon))
        && node.triggers.iter().any(NodeTrigger::presses)
    {
        return (S::None, None, None);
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
    if (indicator || window_control(node) || matches!(node.role, R::StatusList))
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
    parent: Option<(NodeRole, ReflowShow)>,
    out: &mut Vec<ReflowNode>,
) {
    for node in nodes {
        let section = section(node, inherited);
        let (show, label, art) = show(
            node,
            resources,
            parent.map(|(role, _)| role),
            parent.map(|(_, show)| show),
        );
        out.push(ReflowNode {
            id: node.id.clone(),
            section,
            show,
            label,
            art,
        });
        walk(
            &node.children,
            resources,
            section,
            Some((node.role, show)),
            out,
        );
    }
}

pub(crate) fn serve(
    tree: &SkinTree,
    popups: &BTreeMap<String, PopupLayout>,
    base: &str,
    images: &BTreeMap<String, Vec<u8>>,
) -> SkinReflow {
    let resources = Resources { base, images };
    let mut nodes = Vec::new();
    walk(
        &tree.root,
        &resources,
        ReflowSection::Frame,
        None,
        &mut nodes,
    );
    text_layers(tree, &mut nodes);
    popup_words(tree, popups, &mut nodes);
    let by_id = by_id(&tree.root);
    nodes.sort_by_key(|node| {
        let n = by_id.get(node.id.as_str()).copied();
        (node.section, rank(node.section, n))
    });
    SkinReflow { nodes }
}

/// A control that opens one of the window's popups, with no words of its
/// own, is named for what the popup is: "Info view" for one holding the
/// Infoview (every pack's info panel: Symbiosis's `MainInfoViewPopup`,
/// Onyx's `InfoPopup`, Alloy's `Infoskin`, Combat's `CombatInfoSkin`),
/// "Menu" for a rail of the pack's controls (StealthX's `MainMenuPopup`
/// and `ChatMenuPopup`), never the action's generic words.
fn popup_words(tree: &SkinTree, popups: &BTreeMap<String, PopupLayout>, nodes: &mut [ReflowNode]) {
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
            .flat_map(super::text_top::subtree)
            .any(|x| x.role == NodeRole::InfoView);
        r.label = Some(if info { "Info view" } else { "Menu" }.to_owned());
    }
}

/// Every node, by id.
fn by_id(nodes: &[SkinNode]) -> BTreeMap<&str, &SkinNode> {
    let mut out = BTreeMap::new();
    let mut stack: Vec<&SkinNode> = nodes.iter().collect();
    while let Some(n) = stack.pop() {
        out.insert(n.id.as_str(), n);
        stack.extend(n.children.iter());
    }
    out
}

/// A node's place in its section, whatever the pack's tree order; nodes of
/// one rank keep the served order.
///
/// - The composer: the typing notice, the message field, its other
///   controls, then Send, so Send stands beside or after the field, never
///   on a row above it (Classic and xSLIMFIRE lay `ChatSend` before
///   `ChatEdit`).
/// - The actions: the pack's own site link (`LaunchUrl`, Total Chaos's
///   `TCLink`) last, after the footer's button bar, so it stands with the
///   footer controls and never on a row of its own above them.
fn rank(section: ReflowSection, node: Option<&SkinNode>) -> u8 {
    let Some(node) = node else { return 1 };
    match (section, node.role) {
        (ReflowSection::Composer, NodeRole::Slot(SlotKey::TypingNotice)) => 0,
        (ReflowSection::Composer, NodeRole::Slot(SlotKey::ChatEdit)) => 1,
        (ReflowSection::Composer, NodeRole::Slot(SlotKey::ChatSend)) => 3,
        (ReflowSection::Composer, _) => 2,
        (ReflowSection::Actions, _)
            if node
                .presses()
                .any(|t| matches!(t.run, SkinAction::LaunchUrl(_))) =>
        {
            3
        }
        _ => 1,
    }
}

/// Whether the node runs an action on a press (the menu title `FileMenu`
/// that opens the menu, not the `XfireMenuText` words laid over it).
fn presses(n: &SkinNode) -> bool {
    n.presses().next().is_some()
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
/// shows the words.
fn text_layers(tree: &SkinTree, nodes: &mut [ReflowNode]) {
    let boxes: BTreeMap<&str, ([i32; 4], &SkinNode)> = tree
        .boxes(super::chat_slots::LARGE.0, super::chat_slots::LARGE.1)
        .into_iter()
        .map(|(n, b)| (n.id.as_str(), (b, n)))
        .collect();
    let controls: Vec<([i32; 4], String)> = nodes
        .iter()
        .filter_map(|r| {
            let (b, n) = boxes.get(r.id.as_str())?;
            (presses(n) && r.show != ReflowShow::Mount)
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
            .any(|(c, w)| same_words(w, words) && super::validate::overlap(*b, *c))
        {
            r.show = ReflowShow::None;
            r.label = None;
        }
    }
}

#[cfg(test)]
#[path = "reflow_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "reflow_order_tests.rs"]
mod order_tests;
