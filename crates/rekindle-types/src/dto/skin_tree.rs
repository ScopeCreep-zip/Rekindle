//! A skin's window as the pack's own component tree (plan SK2, design
//! `sk2/design.md` §5): every Xfire pack describes the whole buddy list as
//! named components (`MainTitleBar`, `MenuBar`, `UserNameField`,
//! `TabbedControl`, `BaseBoard`…) placed by symbolic anchors; the
//! importers resolve the anchors and the Host validates the tree and
//! emits one CSS rule per node. The window kind, minimum size, outsets
//! and frame tiles stay in [`super::skin_layout::WindowLayout`] (SK0), the
//! tree's one carrier, and the pack id in the served
//! [`super::skin_library::SkinFrames`]: one source for each.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::skin::{Insets, RegionState};
use super::skin_action::NodeTrigger;
use super::skin_layout::SkinWindow;
pub use super::skin_title::{TitleSlices as NodeSlices, TitleText as NodeText};
pub use super::skin_tree_label::{GlyphFace, GlyphFaces, LabelAlign, LabelStyle};
pub use super::skin_tree_role::{Edge, LampKey, NodeRole, SlotKey, ViewKey, WindowButtonKind};

pub use super::skin_tree_span::{share_of, Anchor, NodeSpan};
pub use super::skin_tree_target::{NodeTarget, TargetRule};

/// Where one piece of a component's image set draws in its tile's box
/// (Xfire's `Image Type=`, spec A7; the engine's table, `Xfire.exe` UTF-16
/// strings at 0x2b4234-0x2b42bc): the corners once at their natural size,
/// `top`/`bottom` repeated across between the corner columns, `left`/`right`
/// repeated down between the corner rows, `middle` repeated both ways in
/// the rest. A type outside the table (Total Chaos's `center`) is no piece.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PieceSlot {
    TopLeft,
    Top,
    TopRight,
    Left,
    Middle,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl PieceSlot {
    /// Every slot, in drawing-table order.
    pub const ALL: [Self; 9] = [
        Self::TopLeft,
        Self::Top,
        Self::TopRight,
        Self::Left,
        Self::Middle,
        Self::Right,
        Self::BottomLeft,
        Self::Bottom,
        Self::BottomRight,
    ];

    /// The slot an Xfire `Image Type=` names, case-insensitively.
    #[must_use]
    pub fn of_type(t: &str) -> Option<Self> {
        let t = t.trim();
        Self::ALL
            .into_iter()
            .find(|s| s.key().eq_ignore_ascii_case(t))
    }

    /// The pack's (lower-case) type word.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::TopLeft => "topleft",
            Self::Top => "top",
            Self::TopRight => "topright",
            Self::Left => "left",
            Self::Middle => "middle",
            Self::Right => "right",
            Self::BottomLeft => "bottomleft",
            Self::Bottom => "bottom",
            Self::BottomRight => "bottomright",
        }
    }
}

/// One piece: its package image at its natural size, px.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NodePiece {
    pub image: String,
    pub width: u16,
    pub height: u16,
}

/// One state's piece set (spec A7, A10): each state is a whole set drawn at
/// the tile's box size, so its pieces need not match the normal set's.
pub type NodePieces = BTreeMap<PieceSlot, NodePiece>;

/// A node's art: its normal piece set and its other states' sets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NodeArt {
    pub normal: NodePieces,
    /// The tab control's sizing artwork. Its selected page supplies the
    /// paint while this set retains the pack's original image references.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub size_only: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub states: BTreeMap<RegionState, NodePieces>,
    /// The Disabled set the serve draws for a refusal where the pack draws
    /// no visibly distinct one (plan DIS3, `DisabledBy::Served`): a dimmed
    /// copy of what is painted at the node's box, its images made at serve
    /// time and never in the package. The pack's own Disabled set (in
    /// `states`) stays for its window-inactive look. Serve-internal: never
    /// read from a package (an unknown key there) nor sent to the shell,
    /// which draws it through the served stylesheet.
    #[serde(skip)]
    pub refused: Option<NodePieces>,
}

impl NodeArt {
    /// Art of one `middle` piece `width × height` and no other state.
    #[must_use]
    pub fn middle(image: String, width: u16, height: u16) -> Self {
        Self {
            normal: NodePieces::from([(
                PieceSlot::Middle,
                NodePiece {
                    image,
                    width,
                    height,
                },
            )]),
            states: BTreeMap::new(),
            size_only: false,
            refused: None,
        }
    }

    /// Every package image the art names, normal set first.
    pub fn images(&self) -> impl Iterator<Item = &String> {
        self.normal
            .values()
            .chain(self.states.values().flat_map(BTreeMap::values))
            .map(|p| &p.image)
    }
}

/// The Host's words over a node it placed (rule N4, plan SK2-N4): the
/// cloned Communities tab's art is another tab's, label and all.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NodeLabel {
    pub text: String,
    /// `[x, y, width, height]` of the node's box, px from its top-left,
    /// holding the copied art's own word (xslimfire's and Total Chaos's
    /// tabs are one whole picture, "Files" drawn in): the shell fills it
    /// with the pack's ground before the text. `None` when the art draws
    /// no word.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<[u16; 4]>,
    /// A built-in glyph the shell draws in place of `text` when the copied
    /// art is an icon button (Symbiosis's 46 x 48 `ButtonVideosTab`): drawn
    /// in the node's box in the strip's icon colour, `text` its accessible
    /// name and tooltip. `cover`, when served, is the box the glyph
    /// replaces (the copied icon, or a renamed icon title's usable box,
    /// plan SK5). `None` for a worded tab or title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glyph: Option<NodeGlyph>,
    /// The style measured from the source tab's drawn word (plan SK15,
    /// XGlow's `Downloads`); `None`: the shell's label style.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<LabelStyle>,
    /// The cover's and the glyph's or words' colours in each state,
    /// measured from the copied art's state frames (item 12c); `None` for
    /// a label with no cover.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub faces: Option<GlyphFaces>,
    /// `[x, width]`: the run across the node's box the words are laid in,
    /// clear of an icon the copied art draws at its start (StealthX's rail
    /// bullet, in the 27 px its text tile indents): the words sit beside
    /// the icon, never over it (BL22), the box's full height. `None`: the
    /// whole box (or `cover`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words_span: Option<[u16; 2]>,
}

/// The part of a text field's box its pack's interactive siblings cover
/// (plan SK5): px from the field's left and right edges, measured in the
/// tree laid at the window's served minimum (Symbiosis's notifications
/// gear over the end of its name field). The shell lays the field's text
/// and its ellipsis between them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NodeInset {
    pub left: u16,
    pub right: u16,
    /// The text's maximum width in px from its start (the field's left
    /// edge plus `left`), when the press area its text stops at does not
    /// move with the field's far edge as the window grows (plan SK15:
    /// Alloy's name field stretches while its status field's press area
    /// stays at x 171, so a constant `right` would run the name under it
    /// at a wider window); `None` when `right` holds at every width.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_width: Option<u16>,
    /// How far controls reach into an InfoView from its top edge, px: its
    /// content starts below them (Onyx's `CloseInfoView` tab over its
    /// InfoPopup's Infoview covered the first Activity line, Linux skc45).
    /// A text field serves 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub top: u16,
}

// serde's `skip_serializing_if` hands the field by reference.
const fn is_zero(v: &u16) -> bool {
    *v == 0
}

/// The shell's built-in glyphs a [`NodeLabel`] may name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NodeGlyph {
    Communities,
    /// The app mark (plan SK5): a renamed menu title whose node is
    /// icon-shaped (XGlow's 24 x 22 file title), where no legible
    /// "Rekindle" fits; and the brand mark (flame) the Host serves over a
    /// pack's logo in a box at most twice as wide as tall (design `br`).
    Rekindle,
    /// The brand wordmark (flame and word) the Host serves over a pack's
    /// logo or Xfire decor in a box more than twice as wide as tall
    /// (design `br`: Xfire Classic's 87 x 19 logo).
    #[serde(rename = "rekindleWordmark")]
    RekindleWordmark,
    /// The small brand mark (flame drawn for small sizes) over a pack's
    /// logo at most 16 px tall that takes no wordmark (Total Chaos's
    /// 23 x 9, the 16 x 16 logos).
    #[serde(rename = "rekindleMarkSmall")]
    RekindleMarkSmall,
    /// A window control's sign, drawn in compact layout where the pack's
    /// art is no complete compact icon (XGlow's chat close, a 93 x 17
    /// banner): the close cross, the minimize bar, the maximize box.
    #[serde(rename = "windowClose")]
    WindowClose,
    #[serde(rename = "windowMinimize")]
    WindowMinimize,
    #[serde(rename = "windowMaximize")]
    WindowMaximize,
}

/// A content-sized text (plan SK15b): Xfire's `Class=Text
/// Stretch=ToContent` component (the menu titles, Onyx
/// `components.xml:268-273`; Combat `combat.ini:188-196`), as wide as its
/// words, at least `min` and at most `max` px (its `MinWidth`/`MaxWidth`,
/// each capped by the importer at the room its parent leaves it, so a
/// served width never leaves the parent). The Host sizes it to the words
/// it serves over the node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContentFit {
    pub min: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<u16>,
}

/// Who draws an interactive node's disabled look (plan E7.7 CR1, owner
/// ruling: a disabled button is visibly disabled): `Pack`, the pack ships
/// a `--disabled` state image for the node's art (xslimfire's
/// `node-chatbutton--disabled.png`) that differs visibly from its Normal
/// art; `Served`, it ships none, so the serve draws a dimmed copy of what
/// is painted at the node's box as its Disabled layer, shown for a refusal
/// (plan DIS3: Alloy's `HostChatButton`, whose art equals its tab's art
/// under it); `Shell`, no copy can carry its look (text parts, Host-worded
/// nodes, composed rows), so the shell dims it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DisabledBy {
    Pack,
    Served,
    Shell,
}

/// One component of the pack's tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SkinNode {
    /// The pack's tile name, unique in the tree.
    pub id: String,
    pub role: NodeRole,
    pub x: NodeSpan,
    pub y: NodeSpan,
    /// The pack's `Z`.
    #[serde(default)]
    pub z: i16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art: Option<NodeArt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<NodeText>,
    /// Words the Host draws over the node (rule N4's Communities tab,
    /// whose art is a clone of another tab's): never a pack's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<NodeLabel>,
    /// How far the pack's interactive siblings reach into a text field
    /// (plan SK5): the shell lays the field's text inside it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inset: Option<NodeInset>,
    /// The Host's target box for a small interactive node (plan SK7).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<NodeTarget>,
    /// A content-sized text's width limits (plan SK15b): the Host sets its
    /// width from its served words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit: Option<ContentFit>,
    /// The tab whose view shows this node (a view's button row).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shows_with: Option<ViewKey>,
    /// The pack's `ControlGroupId` (`xfirecomponents.xml:1172`, `:1983`):
    /// the tab controls of one group switch together.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control_group: Option<u16>,
    /// Who draws its disabled look, on every interactive node; served by
    /// the Host (`rekindle_skin::skin_tree::disabled`), never authored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disabled_by: Option<DisabledBy>,
    /// The pack's `(event, action)` pairs (plan SK2-A, decision 36): the
    /// tile's own, then its component's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub triggers: Vec<NodeTrigger>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<SkinNode>,
}

/// The window's component tree: the root's children, laid in the pack's
/// window: the whole window less `outsets`, the overhang of the nodes the
/// pack lays outside its own window (Total Chaos's `MainTitleBar`
/// `OutdentLeft="1"`), which the layout's outsets include.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SkinTree {
    pub outsets: Insets,
    pub root: Vec<SkinNode>,
    /// IDs of status-menu controls restored with a synthesized status field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub restored_status_controls: Vec<String>,
}

impl SkinTree {
    /// Every node, depth first, with its box in a window `w × h`.
    #[must_use]
    pub fn boxes(&self, w: i32, h: i32) -> Vec<(&SkinNode, [i32; 4])> {
        // An `After` span starts past its sibling's box, laid before it in
        // the level (the importer chains only on earlier-resolved siblings;
        // tree order is resolution order).
        fn level<'a>(
            nodes: &'a [SkinNode],
            parent: [i32; 4],
            out: &mut Vec<(&'a SkinNode, [i32; 4])>,
        ) {
            let mut laid: Vec<(&str, [i32; 4])> = Vec::new();
            for node in nodes {
                let place = |span: &NodeSpan, i: usize| {
                    let past = span.after().and_then(|(sib, _)| {
                        let b = laid.iter().find(|(id, _)| id.eq_ignore_ascii_case(sib))?.1;
                        span.place_from(parent[i + 2], b[i] - parent[i] + b[i + 2])
                    });
                    past.unwrap_or_else(|| span.place(parent[i + 2]))
                };
                let (left, wide) = place(&node.x, 0);
                let (top, tall) = place(&node.y, 1);
                let area = [parent[0] + left, parent[1] + top, wide, tall];
                out.push((node, area));
                laid.push((&node.id, area));
                level(&node.children, area, out);
            }
        }
        let mut out = Vec::new();
        let over = self.outsets;
        let (left, top) = (i32::from(over.left), i32::from(over.top));
        let pack = [
            left,
            top,
            w - left - i32::from(over.right),
            h - top - i32::from(over.bottom),
        ];
        level(&self.root, pack, &mut out);
        out
    }
}

/// One node of a window's shell outline (plan SK2-S2): what the webview
/// binds into each `div[data-skin-node]`. It carries no box: every
/// position comes from the Host's emitted rules (design §5), so the shell
/// only nests the divs in the pack's document order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShellNode {
    pub id: String,
    pub role: NodeRole,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shows_with: Option<ViewKey>,
    /// The pack's `ControlGroupId` (`xfirecomponents.xml:1172`, `:1983`):
    /// the tab controls of one group switch together.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control_group: Option<u16>,
    /// Who draws its disabled look, on every interactive node; served by
    /// the Host (`rekindle_skin::skin_tree::disabled`), never authored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disabled_by: Option<DisabledBy>,
    /// A refusal that applies for the life of this served control.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disabled_reason: Option<String>,
    /// The Host's words over the node (rule N4), drawn by the shell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<NodeLabel>,
    /// Accessible names for the engine menus this node opens, keyed by
    /// menu action argument. Independent of the node's painted label.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub menu_names: BTreeMap<super::skin_action::EngineMenu, String>,
    /// The Host's accessible name for an art-only control whose action
    /// alone would not tell it from another (two popup launchers: "Show
    /// menus" and "Show info"). Independent of the painted label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// How far the pack's interactive siblings reach into a text field
    /// (plan SK5): the shell lays the field's text inside it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inset: Option<NodeInset>,
    /// The Host's target box for a small interactive node (plan SK7).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<NodeTarget>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub triggers: Vec<NodeTrigger>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<ShellNode>,
}

/// A window kind's shell outline: the served tree's nodes, roles and
/// nesting, for the window whose `data-skin-window` names `window`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SkinShell {
    pub window: SkinWindow,
    /// The popup this outline is and where it sits, else the window's own
    /// tree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub popup: Option<ShellPopup>,
    pub root: Vec<ShellNode>,
    /// Responsive presentation of this framed tree. Popups use their own placement.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reflow: Option<super::skin_reflow::SkinReflow>,
    /// Rekindle's items for each engine menu the pack's buttons open
    /// (design §2.6), so the shell draws a pressed menu from the same
    /// answer that laid its button.
    pub menus: super::skin_action::MenuRegistry,
    /// The window's served minimum (logical px), the frame's outsets
    /// included: the lower bound for authored presentation (ADR 0024).
    /// A popup's is its frame's at the launching window's minimum.
    pub min_width: u16,
    pub min_height: u16,
    /// The smallest size the desktop lets the window take (logical px)
    /// while it wears this skin (`rekindle_skin::skin_tree::reflow_rows::
    /// pack_floor`): the served minimum, or lower where the pack's
    /// reflowed flow is usable smaller; between the two the skin lays
    /// reflowed. A popup's is its minimum.
    pub floor_width: u16,
    pub floor_height: u16,
    /// The window's served maximum (logical px), `None` on an axis with no
    /// limit: Rekindle's ceiling for its kind raised to the pack's minimum
    /// and default, lowered to the pack's maximum
    /// (`rekindle_skin::shape::max_size`), used for initial sizing. A popup
    /// is placed from `popup` and has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_width: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_height: Option<u16>,
    /// The `skin://` href of every image this tree's own rules draw that
    /// `SkinApplied::images` (the shared sheet's) does not list, so only a
    /// window binding this shell decodes them before it shows the sheet
    /// (plan SK4).
    pub images: Vec<String>,
}

/// A popup outline's name (its key in the window's `popups`) and its
/// placement beside the launching window, served on the shell so a
/// frontend places the popup from the shell alone (plan SK2-P1c): the
/// window's [`super::skin_layout::PopupLayout`] less its tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShellPopup {
    pub name: String,
    pub anchor: super::skin_layout::PopupAnchor,
    pub width: u16,
    pub min_width: u16,
    pub min_height: u16,
    pub y: NodeSpan,
}

impl SkinNode {
    /// The artwork painted by this node, excluding tab control sizing art.
    #[must_use]
    pub fn paint_art(&self) -> Option<&NodeArt> {
        self.art.as_ref().filter(|art| !art.size_only)
    }

    /// The node's pressing triggers and its parts' (a control's label
    /// tile holding the part that runs it, StealthX's `XfireMenuText` >
    /// `FileMenu`).
    pub fn presses(&self) -> impl Iterator<Item = &NodeTrigger> {
        self.triggers
            .iter()
            .chain(
                self.children
                    .iter()
                    .filter(|c| c.role == NodeRole::Part)
                    .flat_map(|c| c.triggers.iter()),
            )
            .filter(|t| t.presses())
    }

    /// Whether the node takes input ([`NodeRole::interactive`] over its
    /// own and its parts' triggers).
    #[must_use]
    pub fn interactive(&self) -> bool {
        let presses: Vec<NodeTrigger> = self.presses().cloned().collect();
        self.role.interactive(&presses)
    }

    /// The edge a pointer trigger resizes the window from (a pack's
    /// `Resize<Edge>` on a grip strip).
    #[must_use]
    pub fn resize_edge(&self) -> Option<Edge> {
        self.triggers.iter().find_map(|t| match t.run {
            super::skin_action::SkinAction::Resize(e) if t.on.pointer() => Some(e),
            _ => None,
        })
    }

    /// Whether the node is a window drag area: it takes the pointer, and
    /// only for the window's frame gestures
    /// ([`NodeTrigger::frame_gesture`]: move, double-click maximize), with
    /// no resize (a resize grip, [`Self::resize_edge`]). Onyx's `TopLeft`
    /// (`leftDown` drags, `doubleClick` maximizes) is one.
    #[must_use]
    pub fn drag_area(&self) -> bool {
        let mut pointer = self.triggers.iter().filter(|t| t.on.pointer()).peekable();
        pointer.peek().is_some()
            && pointer.all(NodeTrigger::frame_gesture)
            && self.resize_edge().is_none()
    }

    /// Whether the node is a frame node: a resize grip or a drag area,
    /// whose pointer area never takes a press over a press control
    /// (plan SK11, the skin's `target::grips`).
    #[must_use]
    pub fn frame_node(&self) -> bool {
        self.resize_edge().is_some() || self.drag_area()
    }

    fn shell(&self) -> ShellNode {
        ShellNode {
            id: self.id.clone(),
            role: self.role,
            shows_with: self.shows_with,
            control_group: self.control_group,
            disabled_by: self.disabled_by,
            disabled_reason: None,
            label: self.label.clone(),
            menu_names: BTreeMap::new(),
            name: None,
            inset: self.inset,
            target: self.target,
            triggers: self.triggers.clone(),
            children: self.children.iter().map(Self::shell).collect(),
        }
    }
}

impl SkinTree {
    /// The tree's outline for `window`'s shell: ids, roles and nesting,
    /// with the window's served minimum `min` (width, height) and the
    /// tree's own `images`; its maximum is the server's to set.
    #[must_use]
    pub fn shell(&self, window: SkinWindow, min: (u16, u16), images: Vec<String>) -> SkinShell {
        SkinShell {
            window,
            popup: None,
            root: self.root.iter().map(SkinNode::shell).collect(),
            reflow: None,
            menus: super::skin_action::MenuRegistry::for_window(
                window,
                "",
                None,
                &super::skin_action::ShellOwns::default(),
            ),
            min_width: min.0,
            min_height: min.1,
            floor_width: min.0,
            floor_height: min.1,
            max_width: None,
            max_height: None,
            images,
        }
    }
}
