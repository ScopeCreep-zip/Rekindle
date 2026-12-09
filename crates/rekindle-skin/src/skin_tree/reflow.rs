//! Project a validated tree into semantic flow order. Control identities and
//! their behavior stay on the same shell tree in both presentation modes.

use std::collections::BTreeMap;

use rekindle_types::dto::skin::PopupLayout;
use rekindle_types::dto::skin_action::{NodeTrigger, SkinAction};
use rekindle_types::dto::skin_reflow::{
    ReflowArt, ReflowNode, ReflowSection, ReflowShow, SkinReflow,
};
use rekindle_types::dto::skin_tree::{
    NodeArt, NodeGlyph, NodePiece, NodePieces, NodeRole, SkinNode, SkinTree, SlotKey,
    WindowButtonKind,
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
        | NodeRole::ChatTitle => S::Title,
        NodeRole::WindowButton(_) => S::Controls,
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
        // This authored mount is outside the compact flow. The status
        // row stays inside ChatArea when only the compact flow is drawn.
        NodeRole::Slot(SlotKey::DirectChatToolbar) => S::Frame,
        _ if node.resize_edge().is_some() => S::Frame,
        _ if node.presses().any(|t| {
            matches!(
                t.run,
                SkinAction::Close | SkinAction::Minimize | SkinAction::Maximize
            )
        }) =>
        {
            S::Controls
        }
        _ if node.presses().any(|t| matches!(t.run, SkinAction::Menu(_))) => S::Title,
        _ if inherited == S::Frame && node.interactive() => S::Actions,
        _ => inherited,
    }
}

fn label(node: &SkinNode) -> Option<String> {
    if let Some(label) = &node.label {
        // A caption can match the case cut into its tab bitmap. In flow
        // the same view uses its ordinary title.
        if let NodeRole::Tab(view) = node.role {
            let title = view.title();
            if label.text.eq_ignore_ascii_case(title) {
                return Some(title.to_owned());
            }
        }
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
    popups: &'a BTreeMap<String, PopupLayout>,
}

/// A control may reuse a complete image in every state. A sliced control
/// can have words or chrome spread across its pieces.
fn complete_piece(set: &NodePieces, max: (u16, u16)) -> Option<&NodePiece> {
    let piece = set.values().next()?;
    (set.len() == 1 && (1..=max.0).contains(&piece.width) && (1..=max.1).contains(&piece.height))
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

    fn art(&self, art: &NodeArt, max: (u16, u16)) -> Option<ReflowArt> {
        Some(ReflowArt {
            normal: self.piece(complete_piece(&art.normal, max)?)?,
            states: art
                .states
                .iter()
                .map(|(&state, set)| Some((state, self.piece(complete_piece(set, max)?)?)))
                .collect::<Option<_>>()?,
            refused: match &art.refused {
                Some(set) => Some(self.piece(complete_piece(set, max)?)?),
                None => None,
            },
        })
    }

    fn opens_info(&self, node: &SkinNode) -> bool {
        node.presses().any(|trigger| {
            let SkinAction::LaunchPopup(launch) = &trigger.run else {
                return false;
            };
            self.popups.get(&launch.popup).is_some_and(|popup| {
                super::community_row::find(&popup.tree.root, &|n| n.role == NodeRole::InfoView)
                    .is_some()
            })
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

/// A window control's Host sign, by the caption it is (its role, else its name), else by what
/// its first press does: drawn where the pack's art is no complete compact icon. A close that
/// hides keeps the close sign (xSLIMFIRE's main `CloseBox` runs `AppMinimize`, and drew the
/// same bar as its minimize, skc46t).
fn window_glyph(node: &SkinNode) -> Option<NodeGlyph> {
    use WindowButtonKind as K;
    if !window_control(node) {
        return None;
    }
    let kind = match node.role {
        NodeRole::WindowButton(k) => Some(k),
        _ => super::roles::caption(&node.id.to_ascii_lowercase()),
    };
    let pressed = || {
        node.presses().find_map(|t| match t.run {
            SkinAction::Close => Some(K::Close),
            SkinAction::Minimize => Some(K::Minimize),
            SkinAction::Maximize => Some(K::Maximize),
            _ => None,
        })
    };
    kind.or_else(pressed).map(|k| match k {
        K::Close => NodeGlyph::WindowClose,
        K::Minimize => NodeGlyph::WindowMinimize,
        K::Maximize => NodeGlyph::WindowMaximize,
    })
}

fn show(
    node: &SkinNode,
    resources: &Resources<'_>,
    parent: Option<NodeRole>,
    parent_show: Option<ReflowShow>,
    under_mark: bool,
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
        let art = if node.role == R::Slot(SlotKey::ChatSend) {
            node.paint_art()
                .and_then(|art| resources.art(art, (96, 52)))
        } else {
            None
        };
        return (S::Mount, None, art);
    }
    // A part's presses are its parent's (`SkinNode::presses`): Classic's
    // `FileMenu` is the press region of the `XfireMenuText` title that
    // opens the menu. Where the parent is drawn, the part covers it: the
    // title's words drawn once, pressed through the part (which holds the
    // press, `menu:file`); otherwise the part is drawn itself.
    if node.role == R::Part
        && matches!(parent_show, Some(S::Text | S::Icon))
        && node.triggers.iter().any(NodeTrigger::presses)
    {
        return (S::Cover, label(node), None);
    }
    // A press region inside a node drawn as the Rekindle mark (Classic's
    // `TheXCover`, the System menu over its logo): the mark is the control,
    // drawn once, and the region presses over it with the Host's words.
    let glyph = node.label.as_ref().is_some_and(|l| l.glyph.is_some());
    if under_mark && !glyph && node.triggers.iter().any(NodeTrigger::presses) {
        return (S::Cover, label(node), None);
    }
    // A menu title shows the menu's words, even where the pack drew them as
    // a rebranded wordmark: the window's logo draws the Rekindle mark, and
    // a title drawn as the mark again beside it read as one doubled mark
    // (Linux skc46t: Simple X's `XfireMenuText` by its `Logo`, x 15-87).
    if node.role == R::MenuTitle {
        return (S::Text, label(node), None);
    }
    // A tab shows its words in flow, as its strip's other tabs do (Linux
    // crit49 T38: the Communities tab, served the community glyph for an
    // icon strip, stood as a bare glyph among worded tabs).
    if matches!(node.role, R::Tab(_)) && node.label.is_some() {
        return (S::Text, label(node), None);
    }
    // A branded glyph is already supplied by the node's validated label.
    if node
        .label
        .as_ref()
        .is_some_and(|label| label.glyph.is_some())
    {
        return (S::Icon, label(node), None);
    }
    if resources.opens_info(node) && node.label.is_none() {
        if let Some(art) = node
            .paint_art()
            .and_then(|art| resources.art(art, (96, 120)))
        {
            return (S::Text, label(node), Some(art));
        }
    }
    // Prefer words to bitmap text. A window caption button can use its
    // complete, bounded icon, with the Host's words as its accessible name.
    let indicator = matches!(node.role, R::Lamp(_) | R::TalkingState)
        || (node.role == R::Part && matches!(parent, Some(R::Lamp(_) | R::TalkingState)));
    if (indicator || window_control(node) || matches!(node.role, R::StatusList))
        && node.label.is_none()
    {
        // A window control's art carries its sign only at 8 px a side or
        // more: xSLIMFIRE's 9 x 5 close and minimize are one bar each,
        // telling the two apart by nothing.
        let legible = !window_control(node)
            || node
                .paint_art()
                .and_then(|art| complete_piece(&art.normal, (48, 48)))
                .is_some_and(|p| p.width >= 8 && p.height >= 8);
        if let Some(icon) = node
            .paint_art()
            .filter(|_| legible)
            .and_then(|art| resources.art(art, (48, 48)))
        {
            return (S::Icon, label(node), Some(icon));
        }
        // No complete, legible compact icon (XGlow's chat close, a 93 x 17
        // banner; xSLIMFIRE's 9 x 5 bars): the Host's sign for the control,
        // never its words.
        if window_glyph(node).is_some() {
            return (S::Icon, label(node), None);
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

/// Where `walk` stands: the parent's role and presentation, and whether an
/// ancestor is drawn as the Rekindle mark (an Icon from a branded glyph).
#[derive(Clone, Copy)]
struct Within {
    parent: Option<(NodeRole, ReflowShow)>,
    under_mark: bool,
}

fn walk(
    nodes: &[SkinNode],
    resources: &Resources<'_>,
    inherited: ReflowSection,
    within: Within,
    out: &mut Vec<ReflowNode>,
) {
    for node in nodes {
        let section = section(node, inherited);
        let (show, label, art) = show(
            node,
            resources,
            within.parent.map(|(role, _)| role),
            within.parent.map(|(_, show)| show),
            within.under_mark,
        );
        let mark =
            show == ReflowShow::Icon && node.label.as_ref().is_some_and(|l| l.glyph.is_some());
        let glyph = (show == ReflowShow::Icon && art.is_none() && !mark)
            .then(|| window_glyph(node))
            .flatten();
        out.push(ReflowNode {
            id: node.id.clone(),
            section,
            show,
            label,
            art,
            glyph,
            extent: None,
        });
        walk(
            &node.children,
            resources,
            section,
            Within {
                parent: Some((node.role, show)),
                under_mark: within.under_mark || mark,
            },
            out,
        );
    }
}

/// The reflow of `tree`, whose frame rules are laid in window `at`.
pub(crate) fn serve(
    (tree, at): (&SkinTree, (i32, i32)),
    popups: &BTreeMap<String, PopupLayout>,
    base: &str,
    images: &BTreeMap<String, Vec<u8>>,
) -> SkinReflow {
    let resources = Resources {
        base,
        images,
        popups,
    };
    let mut nodes = Vec::new();
    walk(
        &tree.root,
        &resources,
        ReflowSection::Frame,
        Within {
            parent: None,
            under_mark: false,
        },
        &mut nodes,
    );
    text_layers(tree, &mut nodes);
    let mut shows: BTreeMap<String, ReflowShow> =
        nodes.iter().map(|r| (r.id.clone(), r.show)).collect();
    empty_groups(&tree.root, &mut shows);
    for r in &mut nodes {
        r.show = shows.get(&r.id).copied().unwrap_or(r.show);
    }
    popup_words(tree, popups, &mut nodes);
    let by_id = by_id(&tree.root);
    nodes.sort_by_key(|node| {
        let n = by_id.get(node.id.as_str()).copied();
        (node.section, rank(node.section, n))
    });
    SkinReflow {
        nodes,
        budget: None,
        stacks: super::css::reflow_frame::stacks(tree, at),
        tight: false,
    }
}

/// Use shorter action captions in the tighter layout.
pub(crate) fn tighten(reflow: &mut SkinReflow) {
    reflow.tight = true;
    for node in &mut reflow.nodes {
        if node.section != ReflowSection::Actions {
            continue;
        }
        if let Some(label) = node.label.as_mut() {
            match label.as_str() {
                "Chat friend" => *label = "Chat".into(),
                "Profile friend" => *label = "Profile".into(),
                "Join friend’s game" => *label = "Join game".into(),
                _ => {}
            }
        }
    }
}

/// A group draws nothing of its own, so one whose whole subtree draws
/// nothing is omitted, never laid as an empty box (Linux skc46t: Total
/// Chaos's community `TabButtonArea`, every row of it empty there, and a
/// `ButtonNotificationsTabControl` of decor alone laid 0 x 0). Whether
/// `nodes` draw anything.
fn empty_groups(nodes: &[SkinNode], shows: &mut BTreeMap<String, ReflowShow>) -> bool {
    let mut any = false;
    for n in nodes {
        let inner = empty_groups(&n.children, shows);
        if let Some(show) = shows.get_mut(&n.id) {
            if *show == ReflowShow::Group && !inner {
                *show = ReflowShow::None;
            }
            any |= *show != ReflowShow::None;
        }
    }
    any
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
/// shows the words. A layer that holds nodes of its own (Classic's
/// `TabNormalText` caption over its `TabNormalButton` tab) keeps its place
/// as a group without words: an omitted node takes its subtree with it, and
/// the tabs vanished (Linux skc45).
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
            .any(|(c, w)| same_words(w, words) && super::validate::overlap(*b, *c))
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

#[cfg(test)]
#[path = "reflow_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "reflow_order_tests.rs"]
mod order_tests;

#[cfg(test)]
#[path = "reflow_role_tests.rs"]
mod role_tests;
