//! The Host's checks on a component tree (plan SK2, design §5
//! "Validation"); a tree that breaks one refuses the package (no
//! fallback, no half-laid tree). The required set is what the pack
//! declares: nothing the original lacks is ever required.
//!
//! 1. every node has a role from the closed vocabulary (the importer's
//!    table refuses an unknown component), and a `Part` is never a root;
//! 2. ids are unique (the importer refuses an anchor that does not resolve);
//! 3. every node with a size lies inside the window (the frame grown by its
//!    outsets: the overhangs) at its smallest size;
//! 4. interactive nodes may overlap (plan SK2 lead decision 6): stacking is
//!    the pack's document order (a higher `Z` above, then a later sibling
//!    above, a child above its parent), as Xfire drew; an interactive node
//!    is refused only when one later-stacked interactive node covers its
//!    whole box (it could never be reached), unless the two show with
//!    different views (a button row per tab) or lie on different pages of
//!    one button bar (a `Class=TabControl` shows one child at a time:
//!    StealthX's `ChatTab` pages `HostChatButton`/`JoinChatButton`/
//!    `LeaveChatButton` by chat state, `GroupMessage(0/1/2)`,
//!    `components.xml:705-712`); an edge grip yields to the
//!    interactive nodes above it in the window's global order (lead
//!    decision 10: effective z through the parent chain, [`Stack::yields`]):
//!    it stacks below its siblings at its `Z` ([`stack_z`]), so its served
//!    target box ([`super::target::grip_targets`]) never takes their press;
//! 5. every interactive node has a box, and its target (the Host's served
//!    target box, plan SK7 [`super::target`], else its box grown to 24×24
//!    about its centre and shifted inward at the window's edges: lead
//!    decision 2, an edge grip's area stays in the window) lies
//!    inside the window; a text-sized node (a menu, tab or edit field, no
//!    art) is sized by its text at render, so its target is checked on the
//!    rendered window, not on its 0 px import box;
//! 6. each singleton role appears at most once (lead decision 7: the title
//!    strip, the window boxes, the name and status fields, the views;
//!    [`NodeRole::singleton`]); the rest repeat per view or tab;
//! 7. a `Views` node has a `View(Friends)`;
//! 8. every `ButtonRow(v)` has a matching `View(v)`;
//! 9. every art image is in the package;
//! 10. the frame tiles keep SK0's rules ([`crate::shape::check`] runs them
//!     on the same layout; the tree adds no frame tile). SK0's "frame tiles
//!     stay out of the content rect" belonged to the frame-around-our-app
//!     model and is withdrawn (lead decision 3): the window's background art
//!     may lie under any component, the views included; the views node draws
//!     opaque instead (its stylesheet rule's background).
//! 11. co-visible nodes cannot repeat exactly the same paint in one box.
//!     Distinct art can compose, and different views or pages can reuse it.

use std::collections::{BTreeMap, BTreeSet};

use rekindle_types::dto::skin::{SkinError, SkinRule, WindowLayout};
use rekindle_types::dto::skin_action::{
    AppSignal, EngineMenu, NodeState, NodeTrigger, SkinAction, SkinEvent,
};
use rekindle_types::dto::skin_tree::{NodeArt, NodeRole, NodeSpan, SkinNode, SkinTree, ViewKey};

/// The most nodes a tree may hold.
pub const MAX_NODES: usize = 512;

/// The smallest hit area of an interactive node, px.
pub const HIT: i32 = 24;

fn bad(field: &str, expected: &str) -> SkinError {
    SkinError::new(
        field,
        SkinRule::BadValue {
            field: field.to_owned(),
            expected: expected.to_owned(),
        },
    )
}

/// Whether boxes `a` and `b` share a positive area.
#[must_use]
pub fn overlap(a: [i32; 4], b: [i32; 4]) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

fn inside(b: [i32; 4], w: i32, h: i32) -> bool {
    b[0] >= 0 && b[1] >= 0 && b[0] + b[2] <= w && b[1] + b[3] <= h
}

/// Whether the node is seen or touched (plan SK2 lead decision 14): it
/// draws art, takes input, or is a part the shell renders. An art-less
/// wrapper (`Group`) is a layout box only (Classic's `StatusWrapper`, whose
/// slices the status strip draws): it never grows the window, and what of
/// it lies outside is never seen.
#[must_use]
pub fn shown(n: &SkinNode) -> bool {
    n.art.is_some() || n.role != NodeRole::Group
}

/// A node sized by its text at render: a menu or tab drawn as text, or a
/// status or name edit field (a text box one line of its font tall: SimpleX's
/// `[StatusEdit]` has no art and no size), with no art (its import box is
/// 0 px on an axis).
#[must_use]
pub fn text_sized(n: &SkinNode) -> bool {
    let empty = |s: NodeSpan| matches!(s, NodeSpan::Fixed { size: 0, .. });
    n.art.is_none()
        && matches!(
            n.role,
            NodeRole::MenuTitle
                | NodeRole::Tab(_)
                | NodeRole::ViewTitle(_)
                | NodeRole::StatusText
                | NodeRole::NameField
        )
        && (empty(n.x.clone()) || empty(n.y.clone()))
}

/// The node's hit area in a `win_w × win_h` window: its box grown to 24×24
/// about its centre, then shifted inward to lie inside the window.
#[must_use]
pub fn hit_area(area: [i32; 4], (win_w, win_h): (i32, i32)) -> [i32; 4] {
    let grow = |at: i32, len: i32, win: i32| {
        let full = len.max(HIT);
        ((at - (full - len) / 2).min(win - full).max(0), full)
    };
    let (left, width) = grow(area[0], area[2], win_w);
    let (top, height) = grow(area[1], area[3], win_h);
    [left, top, width, height]
}

/// A node's z-index in the stylesheet (lead decision 6): three times its
/// `Z`, less one for a corner grip and two for an edge grip, so a grip
/// stacks below its siblings at its `Z` (its target box yields to the nodes
/// it overlaps) and above those below it, and a corner above the edges it
/// meets (plan SK11: the corner's 24 x 24 box takes the window's corner,
/// as a window manager's hit test checks the corners before the edges).
#[must_use]
pub fn stack_z(n: &SkinNode) -> i32 {
    let rank = match n.resize_edge() {
        None => 0,
        Some(e) if e.corner() => 1,
        Some(_) => 2,
    };
    3 * i32::from(n.z) - rank
}

/// The window's global stacking order (lead decisions 6 and 10).
pub struct Stack<'a> {
    /// Each node's path of its and its ancestors' `(`[`stack_z`]`, sibling
    /// index)`, root first: a path stacks above another when it is greater
    /// at their first difference, or extends it (a child above its parent).
    path: BTreeMap<&'a str, Vec<(i32, usize)>>,
    /// Each node's effective z: the highest [`stack_z`] through its parent
    /// chain (xSLIMFIRE's `CloseBox` `Z=3` inside `MainTitleBar` `Z=1` is at
    /// 3, above the root `ResizeUp` `Z=2`).
    effective: BTreeMap<&'a str, i32>,
}

impl<'a> Stack<'a> {
    /// The stacking of every node under `root`.
    #[must_use]
    pub fn new(root: &'a [SkinNode]) -> Self {
        fn walk<'a>(nodes: &'a [SkinNode], path: &[(i32, usize)], s: &mut Stack<'a>) {
            for (i, n) in nodes.iter().enumerate() {
                let mut own = path.to_vec();
                own.push((stack_z(n), i));
                let z = own.iter().map(|(z, _)| *z).max().unwrap_or(0);
                walk(&n.children, &own, s);
                s.path.insert(n.id.as_str(), own);
                s.effective.insert(n.id.as_str(), z);
            }
        }
        let mut s = Stack {
            path: BTreeMap::new(),
            effective: BTreeMap::new(),
        };
        walk(root, &[], &mut s);
        s
    }

    /// Whether `a` stacks above `b` in document order.
    #[must_use]
    pub fn above(&self, a: &str, b: &str) -> bool {
        self.path.get(a) > self.path.get(b)
    }

    /// Whether the grip `grip` yields to `other` (lead decision 10): `other`
    /// is above it in the window's global order, by effective z, then by
    /// document order.
    #[must_use]
    pub fn yields(&self, grip: &str, other: &str) -> bool {
        match self.effective.get(other).cmp(&self.effective.get(grip)) {
            std::cmp::Ordering::Greater => true,
            std::cmp::Ordering::Less => false,
            std::cmp::Ordering::Equal => self.above(other, grip),
        }
    }
}

fn contains(outer: [i32; 4], inner: [i32; 4]) -> bool {
    outer[0] <= inner[0]
        && outer[1] <= inner[1]
        && inner[0] + inner[2] <= outer[0] + outer[2]
        && inner[1] + inner[3] <= outer[1] + outer[3]
}

fn art_paths(n: &SkinNode) -> impl Iterator<Item = &String> {
    n.art.iter().flat_map(NodeArt::images)
}

/// Each node's view: the `shows_with` of it or its nearest ancestor. Two
/// rows of different views are never shown together (Classic's
/// `GameButton1`/`GameButton2` share a place in the Friends and Servers rows).
fn views_of<'a>(
    nodes: &'a [SkinNode],
    inherited: Option<ViewKey>,
    out: &mut BTreeMap<&'a str, Option<ViewKey>>,
) {
    for n in nodes {
        let v = n.shows_with.or(inherited);
        out.insert(n.id.as_str(), v);
        views_of(&n.children, v, out);
    }
}

/// Each node's pages: for every paged node above it, the node's id and the
/// index of its child the node lies under. A paged node shows one child at
/// a time: a button bar (a tab control: the importer makes one only from
/// `Class=TabControl`/`TabbedControl` or from INI slots grouped per view)
/// or any node of a control group, whose shown child is the group's page
/// (the shell's `offPage`, `SkinTreeWindow.tsx`; Combat's knob stops,
/// `combat.ini` `[TabControl]` `ControlGroupId=2`, all at X15 Y36).
fn pages_of<'a>(
    nodes: &'a [SkinNode],
    inherited: &[(&'a str, usize)],
    parent_group: Option<u16>,
    out: &mut BTreeMap<&'a str, Vec<(&'a str, usize)>>,
) {
    for n in nodes {
        out.insert(n.id.as_str(), inherited.to_vec());
        let mut below = inherited.to_vec();
        if n.control_group.is_some() && n.control_group != parent_group {
            for (i, c) in n.children.iter().enumerate() {
                below.push((n.id.as_str(), i));
                pages_of(std::slice::from_ref(c), &below, n.control_group, out);
                below.pop();
            }
        } else {
            pages_of(&n.children, &below, n.control_group, out);
        }
    }
}

/// Which nodes are never shown together (rule 4): two of different views
/// ([`views_of`]) or on different pages of one paged node ([`pages_of`]).
pub struct Apart<'a> {
    shown: BTreeMap<&'a str, Option<ViewKey>>,
    pages: BTreeMap<&'a str, Vec<(&'a str, usize)>>,
}

impl<'a> Apart<'a> {
    /// The views and pages of every node under `root`.
    #[must_use]
    pub fn new(root: &'a [SkinNode]) -> Self {
        #[cfg(test)]
        crate::work::add(&crate::work::APART, 1);
        let mut shown = BTreeMap::new();
        views_of(root, None, &mut shown);
        let mut pages = BTreeMap::new();
        pages_of(root, &[], None, &mut pages);
        Self { shown, pages }
    }

    /// Whether `a` and `b` are never shown together.
    #[must_use]
    pub fn apart(&self, a: &str, b: &str) -> bool {
        let other_page = match (self.pages.get(a), self.pages.get(b)) {
            (Some(pa), Some(pb)) => pa
                .iter()
                .any(|(bar, i)| pb.iter().any(|(bar2, j)| bar == bar2 && i != j)),
            _ => false,
        };
        other_page
            || match (self.shown.get(a), self.shown.get(b)) {
                (Some(Some(x)), Some(Some(y))) => x != y,
                _ => false,
            }
    }
}

/// Refuses blank static titles and press controls with neither a primary
/// trigger nor a Host disable cause. Name, status and conversation titles
/// have their own runtime bindings.
pub(crate) fn check_controls(field: &str, nodes: &[SkinNode]) -> Result<(), SkinError> {
    for node in nodes {
        if matches!(node.role, NodeRole::MenuTitle | NodeRole::ViewTitle(_))
            && node
                .label
                .as_ref()
                .is_none_or(|label| label.text.trim().is_empty())
            && !title_art(node)
        {
            return Err(bad(&format!("{field}.{}", node.id), "a title label or art"));
        }
        let needs_action = matches!(
            node.role,
            NodeRole::MenuTitle
                | NodeRole::StatusList
                | NodeRole::Tab(_)
                | NodeRole::Knob(_)
                | NodeRole::Button
                | NodeRole::WindowButton(_)
                | NodeRole::RoomName
        );
        let has_reason = node.triggers.iter().any(|trigger| {
            trigger.run == SkinAction::SetState(NodeState::Disabled)
                && matches!(
                    trigger.on,
                    SkinEvent::App(
                        AppSignal::Cannot(_)
                            | AppSignal::Disconnected
                            | AppSignal::ActiveUserTyping
                            | AppSignal::VoiceRinging
                            | AppSignal::UserStartedTalking
                            | AppSignal::NewNotification
                    )
                )
        });
        // A tab or knob is directly pressable on the shell. Menu and
        // button assemblies may delegate their press to an authored part.
        let has_press = if matches!(node.role, NodeRole::Tab(_) | NodeRole::Knob(_)) {
            node.triggers.iter().any(NodeTrigger::presses)
        } else {
            node.presses().next().is_some()
        };
        if needs_action && !has_press && !has_reason {
            return Err(bad(
                &format!("{field}.{}", node.id),
                "a primary trigger or a Host disabled reason",
            ));
        }
        check_controls(field, &node.children)?;
    }
    Ok(())
}

/// Source-aware requirement carried by fresh imports and by the legacy
/// Total Chaos projection. Other trees have no restored controls.
pub(crate) fn check_status_controls(field: &str, tree: &SkinTree) -> Result<(), SkinError> {
    if tree.restored_status_controls.is_empty() {
        return Ok(());
    }
    let boxes = tree.boxes(0, 0);
    if !boxes
        .iter()
        .any(|(node, _)| node.role == NodeRole::StatusText)
    {
        return Err(bad(
            field,
            "the synthesized status field for its declared status menu controls",
        ));
    }
    for id in &tree.restored_status_controls {
        if !boxes.iter().any(|(node, _)| {
            node.id == *id
                && node.role == NodeRole::StatusList
                && node
                    .presses()
                    .any(|trigger| trigger.run == SkinAction::Menu(EngineMenu::Status))
        }) {
            return Err(bad(
                &format!("{field}.{id}"),
                "the synthesized status field's declared status menu control",
            ));
        }
    }
    Ok(())
}

fn title_art(node: &SkinNode) -> bool {
    node.art.as_ref().is_some_and(|art| {
        !art.normal.is_empty()
            || art.states.values().any(|pieces| !pieces.is_empty())
            // Total Chaos's titles draw their words in the shared menu
            // background, which the Host crops for their refused face.
            || art.refused.as_ref().is_some_and(|pieces| !pieces.is_empty())
    }) || node
        .children
        .iter()
        .any(|part| part.role == NodeRole::Part && title_art(part))
}

/// Refuses `tree` (laid in `layout`) when it breaks a rule above.
///
/// # Errors
/// The first rule the tree breaks, its field under `field`.
pub fn check(
    field: &str,
    tree: &SkinTree,
    layout: &WindowLayout,
    images: &BTreeMap<String, Vec<u8>>,
) -> Result<(), SkinError> {
    check_in(field, tree, layout, images, &BTreeSet::new())
}

/// [`check`] for a popup's tree, whose button rows switch the views of the
/// window that launches it (`views`, that window's `View` roles): rule 8
/// finds a row's view in either tree. StealthX's rail `MainMenuPopup`
/// holds `FriendsButtons`/`ServersButtons`/`FilesButtons` (`popups.xml:24-60`)
/// for the views of its window's `TabbedControl` (`mainwindow.xml`), and
/// the rail is a popup tree of its own (design §2.3).
///
/// # Errors
/// As [`check`].
pub fn check_in(
    field: &str,
    tree: &SkinTree,
    layout: &WindowLayout,
    images: &BTreeMap<String, Vec<u8>>,
    views: &BTreeSet<NodeRole>,
) -> Result<(), SkinError> {
    check_controls(field, &tree.root)?;
    check_status_controls(field, tree)?;
    let out = layout.outsets;
    let w = i32::from(layout.min_width) + i32::from(out.left) + i32::from(out.right);
    let h = i32::from(layout.min_height) + i32::from(out.top) + i32::from(out.bottom);
    let boxes = tree.boxes(w, h);
    if boxes.len() > MAX_NODES {
        return Err(bad(field, "at most 512 nodes"));
    }
    if tree.root.iter().any(|n| n.role == NodeRole::Part) {
        return Err(bad(field, "rule 1: a part inside its component"));
    }
    let (mut ids, mut singles, mut roles) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    for (n, b) in &boxes {
        let at = format!("{field}.{}", n.id);
        if !ids.insert(n.id.as_str()) {
            return Err(bad(&at, "rule 2: a unique id"));
        }
        if shown(n) && b[2] > 0 && b[3] > 0 && !inside(*b, w, h) {
            return Err(bad(&at, "rule 3: a node inside the window"));
        }
        let sized = b[2] > 0 && b[3] > 0;
        // The served target (plan SK7), else the 24x24 area it grows to.
        let target = n
            .target
            .map_or_else(|| hit_area(*b, (w, h)), |t| super::target::outer(*b, t));
        if n.interactive()
            && !text_sized(n)
            && (w < HIT || h < HIT || !sized || !inside(target, w, h))
        {
            return Err(bad(
                &at,
                "rule 5: an interactive node with a 24x24 target in the window",
            ));
        }
        if n.role.singleton() && !singles.insert(n.role) {
            return Err(bad(&at, "rule 6: one node per singleton role"));
        }
        roles.insert(n.role);
        if art_paths(n).any(|p| !images.contains_key(p)) {
            return Err(bad(&at, "rule 9: art in the package"));
        }
    }
    let apart = Apart::new(&tree.root);
    if let Some((node, other)) = super::state_art::duplicate(&boxes, &apart, images) {
        return Err(bad(
            &format!("{field}.{node}"),
            &format!("rule 11: independent paint (repeats the paint of {other})"),
        ));
    }
    let apart = |a: &str, b: &str| apart.apart(a, b);
    let stack = Stack::new(&tree.root);
    // A grip covers a node only when it does not yield to it (lead
    // decision 10): its hit area then leaves the node's box.
    let covers = |b: &SkinNode, a: &str| {
        stack.above(&b.id, a) && !(b.resize_edge().is_some() && stack.yields(&b.id, a))
    };
    let live: Vec<_> = boxes
        .iter()
        .filter(|(n, b)| n.interactive() && b[2] > 0 && b[3] > 0)
        .collect();
    for (a, ab) in &live {
        if let Some((b, _)) = live.iter().find(|(b, bb)| {
            b.id != a.id && covers(b, &a.id) && contains(*bb, *ab) && !apart(&a.id, &b.id)
        }) {
            return Err(bad(
                &format!("{field}.{}", a.id),
                &format!(
                    "rule 4: an interactive node another never wholly covers (covered by {})",
                    b.id
                ),
            ));
        }
    }
    if roles.contains(&NodeRole::Views) && !roles.contains(&NodeRole::View(ViewKey::Friends)) {
        return Err(bad(field, "rule 7: the views hold the friends view"));
    }
    for r in &roles {
        if let NodeRole::ButtonRow(v) = r {
            let view = NodeRole::View(*v);
            if !roles.contains(&view) && !views.contains(&view) {
                return Err(bad(field, "rule 8: a button row's view"));
            }
        }
    }
    Ok(())
}
