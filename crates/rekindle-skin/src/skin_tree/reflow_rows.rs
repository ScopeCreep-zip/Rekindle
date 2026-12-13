//! The reflowed window's rows (ADR 0024), owned by the Host: which served
//! nodes stand in the flow, in which section (the shell's `flowOf`,
//! `components/skin-tree/reflow.ts`, lays exactly these), and the block
//! size the flow needs at a width, from the compact layout's constants
//! (`skin-reflow.css`). A pack's window floor ([`pack_floor`]) comes down
//! from its authored minimum only to a size whose flow is usable, so the
//! floor is decided here, not by what a window happens to show.

use std::collections::BTreeMap;

use rekindle_types::dto::skin::SkinWindow;
use rekindle_types::dto::skin_action::{SkinAction, SkinEvent};
use rekindle_types::dto::skin_reflow::{ReflowNode, ReflowSection, ReflowShow, SkinReflow};
use rekindle_types::dto::skin_tree::ShellNode;
use rekindle_types::dto::skin_tree_role::ViewKey;

/// The sections in the order the flow lays them; `Frame` holds no control.
pub const FLOW_SECTIONS: [ReflowSection; 6] = [
    ReflowSection::Title,
    ReflowSection::Controls,
    ReflowSection::Tabs,
    ReflowSection::Content,
    ReflowSection::Composer,
    ReflowSection::Actions,
];

/// Roles that stand in the flow themselves (`FLOW_ROLES`, reflow.ts).
const FLOW_ROLES: [&str; 26] = [
    "button",
    "tab",
    "viewTitle",
    "knob",
    "windowButton",
    "menuBar",
    "menuTitle",
    "nameField",
    "statusText",
    "statusList",
    "chatTitle",
    "titleBar",
    "tabStrip",
    "views",
    "view",
    "infoView",
    "slot",
    "adArea",
    "buttonBar",
    "buttonRow",
    "talkingState",
    "roomName",
    "consoleLabel",
    "lamp",
    "logo",
    "drag",
];

/// A role's serde `kind`, the name the shell matches.
pub(crate) fn kind(n: &ShellNode) -> String {
    serde_json::to_value(n.role)
        .ok()
        .and_then(|v| v.get("kind").and_then(|k| k.as_str()).map(str::to_owned))
        .unwrap_or_default()
}

/// The node's press (`pressAction`): a click, left-down or double-click
/// that neither drags nor resizes the window.
fn presses(n: &ShellNode) -> bool {
    n.triggers.iter().any(|t| {
        matches!(
            t.on,
            SkinEvent::Click | SkinEvent::LeftDown | SkinEvent::DoubleClick
        ) && !matches!(t.run, SkinAction::DragWindow | SkinAction::Resize(_))
    })
}

fn resizes(n: &ShellNode) -> bool {
    n.triggers
        .iter()
        .any(|t| matches!(t.run, SkinAction::Resize(_)))
}

fn index<'a>(
    nodes: &'a [ShellNode],
    parent: Option<&'a ShellNode>,
    by_id: &mut BTreeMap<&'a str, (&'a ShellNode, Option<&'a ShellNode>)>,
) {
    for n in nodes {
        by_id.insert(n.id.as_str(), (n, parent));
        index(&n.children, Some(n), by_id);
    }
}

/// One window's flow: each section's top-level nodes in served order.
pub struct Flow<'a> {
    window: SkinWindow,
    pub sections: Vec<(ReflowSection, Vec<&'a ShellNode>)>,
    pub served: BTreeMap<&'a str, &'a ReflowNode>,
    /// Whether the window has resize grips (its body is inset by them).
    pub grips: bool,
    tight: bool,
    paged: std::collections::BTreeSet<&'a str>,
    /// The kept frame stacks the head sections and actions lie within.
    pub stacks: Option<rekindle_types::dto::skin_reflow::ReflowStacks>,
    /// Each view the window can show (the friends list first): the
    /// budget covers every page, since the floor must hold each of them.
    views: Vec<ViewKey>,
}

/// The flow `flowOf` lays for `reflow` over `root`.
#[must_use]
pub fn flow_of<'a>(window: SkinWindow, reflow: &'a SkinReflow, root: &'a [ShellNode]) -> Flow<'a> {
    let mut by_id = BTreeMap::new();
    index(root, None, &mut by_id);
    let served: BTreeMap<&str, &ReflowNode> =
        reflow.nodes.iter().map(|r| (r.id.as_str(), r)).collect();
    let in_flow = |n: &ShellNode| {
        served.get(n.id.as_str()).is_some_and(|e| {
            e.section != ReflowSection::Frame
                && e.show != ReflowShow::None
                && (FLOW_ROLES.contains(&kind(n).as_str()) || presses(n))
        })
    };
    let flow_ancestor = |n: &ShellNode| {
        let mut p = by_id.get(n.id.as_str()).and_then(|e| e.1);
        while let Some(a) = p {
            if in_flow(a) {
                return Some(a);
            }
            p = by_id.get(a.id.as_str()).and_then(|e| e.1);
        }
        None
    };
    let mut sections: Vec<(ReflowSection, Vec<&ShellNode>)> =
        FLOW_SECTIONS.iter().map(|&s| (s, Vec::new())).collect();
    let mut placed = std::collections::BTreeSet::new();
    let mut grips = false;
    for r in &reflow.nodes {
        let Some(&(n, _)) = by_id.get(r.id.as_str()) else {
            continue;
        };
        if !placed.insert(n.id.as_str()) {
            continue;
        }
        if resizes(n) {
            grips = true;
            continue;
        }
        let own = flow_ancestor(n)
            .is_none_or(|a| served.get(a.id.as_str()).map(|e| e.section) != Some(r.section));
        if !in_flow(n) || !own {
            placed.remove(n.id.as_str());
            continue;
        }
        if let Some((_, list)) = sections.iter_mut().find(|(s, _)| *s == r.section) {
            list.push(n);
        }
    }
    Flow {
        window,
        sections,
        served,
        grips,
        tight: reflow.tight,
        paged: by_id
            .values()
            .filter_map(|(n, parent)| {
                let group = n.control_group?;
                (parent.and_then(|p| p.control_group) != Some(group)).then_some(n.id.as_str())
            })
            .collect(),
        stacks: reflow.stacks,
        views: std::iter::once(ViewKey::Friends)
            .chain(by_id.values().filter_map(|(n, _)| n.shows_with))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect(),
    }
}

#[path = "reflow_rows_size.rs"]
pub mod size;

/// An item's box at `avail`, and whether it starts a row of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Item {
    w: i32,
    h: i32,
    min_w: i32,
    whole_row: bool,
}

/// Serve the same fixed item sizes the row calculation consumes.
pub(crate) fn size_nodes(reflow: &mut SkinReflow, root: &[ShellNode]) {
    let mut nodes = BTreeMap::new();
    index(root, None, &mut nodes);
    for node in &mut reflow.nodes {
        node.extent = nodes
            .get(node.id.as_str())
            .and_then(|(n, _)| size::fixed_extent(n, node, reflow.tight));
    }
}

/// Whether the node is off the page while `view` shows: shown with another
/// view, or a talking state, whose parts are off their page while no one
/// talks.
fn hidden(n: &ShellNode, view: ViewKey) -> bool {
    n.shows_with.is_some_and(|v| v != view) || kind(n) == "talkingState"
}

fn line_width(items: &[Item]) -> i32 {
    items.iter().map(|i| i.w).sum::<i32>()
        + size::GAP * i32::try_from(items.len().saturating_sub(1)).unwrap_or(0)
}

/// Greedy rows of `items` in `avail` px: their height (rows and gaps).
fn rows(items: &[Item], avail: i32) -> (i32, usize) {
    let (mut height, mut line_w, mut line_h, mut count) = (0, 0, 0, 0usize);
    for it in items {
        let w = it.w;
        let fits = line_w > 0 && !it.whole_row && line_w + size::GAP + w <= avail;
        if fits {
            line_w += size::GAP + w;
            line_h = line_h.max(it.h);
        } else {
            if count > 0 {
                height += line_h + size::GAP;
            }
            count += 1;
            line_w = if it.whole_row { avail } else { w };
            line_h = it.h;
        }
    }
    (if count > 0 { height + line_h } else { 0 }, count)
}

impl Flow<'_> {
    fn item(&self, n: &ShellNode, avail: i32, view: ViewKey) -> Option<Item> {
        let r = self.served.get(n.id.as_str())?;
        if hidden(n, view) {
            return None;
        }
        let one = |w, h| {
            Some(Item {
                w,
                h,
                min_w: w,
                whole_row: false,
            })
        };
        if let Some([w, h]) = r.extent {
            return one(i32::from(w), i32::from(h));
        }
        match r.show {
            ReflowShow::Group => {
                let kids = self.kids(n, avail, view);
                if kids.is_empty() {
                    return None;
                }
                let min_w = kids.iter().map(|k| k.min_w).max().unwrap_or(0);
                // A pager shows one item at a time. A page that itself shares
                // the pager's ID still lays all of its own controls.
                if self.paged.contains(n.id.as_str()) {
                    return Some(Item {
                        w: kids.iter().map(|k| k.w).max().unwrap_or(0),
                        h: kids.iter().map(|k| k.h).max().unwrap_or(0),
                        min_w,
                        whole_row: false,
                    });
                }
                let natural = line_width(&kids);
                if r.section == ReflowSection::Controls {
                    return one(natural, kids.iter().map(|k| k.h).max().unwrap_or(0));
                }
                let w = natural.min(avail);
                Some(Item {
                    w,
                    h: rows(&kids, w).0,
                    min_w,
                    whole_row: false,
                })
            }
            ReflowShow::Mount => self
                .holding_strip(n, avail, view)
                .or_else(|| mount(self.window, n, avail, self.tight)),
            _ => None,
        }
    }

    /// A drag strip holding drawn children (Classic's and Onyx's
    /// `MainTitleBar` around the logo and the name) lays them inside it,
    /// sized as a group is: its children's line capped at the row, wrapped
    /// by [`rows`] (`skin-reflow.css`, "A drag strip that holds drawn
    /// children"). A strip with none is the grip alone ([`mount`]).
    fn holding_strip(&self, n: &ShellNode, avail: i32, view: ViewKey) -> Option<Item> {
        if n.role != rekindle_types::dto::skin_tree::NodeRole::Drag {
            return None;
        }
        let kids = self.kids(n, avail, view);
        if kids.is_empty() {
            return None;
        }
        let w = line_width(&kids).min(avail);
        Some(Item {
            w,
            h: rows(&kids, w).0.max(size::TARGET),
            min_w: kids.iter().map(|k| k.min_w).max().unwrap_or(0),
            whole_row: false,
        })
    }

    /// `n`'s children drawn in its box. A child standing in a section of
    /// its own (a window control in the title bar) is drawn there, not here.
    fn kids(&self, n: &ShellNode, avail: i32, view: ViewKey) -> Vec<Item> {
        n.children
            .iter()
            .filter(|c| !self.stands(c))
            .filter_map(|c| self.item(c, avail, view))
            .collect()
    }

    fn stands(&self, n: &ShellNode) -> bool {
        self.sections
            .iter()
            .any(|(_, ns)| ns.iter().any(|m| m.id == n.id))
    }

    fn items(&self, section: ReflowSection, avail: i32, view: ViewKey) -> Vec<Item> {
        self.sections
            .iter()
            .find(|(s, _)| *s == section)
            .map_or_default(|(_, ns)| {
                ns.iter()
                    .filter_map(|n| self.item(n, avail, view))
                    .collect()
            })
    }

    /// The body's content width at window width `width`: inside the
    /// window's inset, the body's scrollbar shown ([`size::SCROLLBAR`]) and
    /// its padding. Every row is budgeted in it.
    #[must_use]
    pub fn body_width(&self, width: i32) -> i32 {
        width - 2 * self.inset() - size::SCROLLBAR - 2 * size::BODY_PAD
    }

    /// The window's inset on each side: its grip zone, else its border.
    #[must_use]
    pub fn inset(&self) -> i32 {
        if self.grips {
            size::GRIP_ZONE
        } else {
            size::BORDER
        }
    }

    /// The flow's rows at window width `width` on its tallest page (Linux
    /// #83: Symbiosis's buddy list at its 265 px floor laid the
    /// communities page's four action rows against the friends page's
    /// three): each drawn section's block size, in order, the body's whole
    /// block size, and the sections that wrap or are cut on any page.
    #[must_use]
    pub fn budget(&self, width: i32) -> Budget {
        let first = self.page(width, ViewKey::Friends);
        let rest = self.views.iter().skip(1).map(|&v| self.page(width, v));
        rest.fold(first, Budget::or_taller)
    }

    /// [`Self::budget`] for the page `view` shows.
    fn page(&self, width: i32, view: ViewKey) -> Budget {
        let body_w = self.body_width(width);
        let mut sections = Vec::new();
        let mut wrapped = Vec::new();
        let mut cut = Vec::new();

        let title_pad = if self.tight {
            size::TIGHT_TITLE_PAD
        } else {
            size::SECTION_PAD
        };
        let controls = self.items(ReflowSection::Controls, body_w, view);
        let controls_w = if controls.is_empty() {
            0
        } else {
            line_width(&controls) + 2 * size::SECTION_PAD
        };
        let title_w = body_w - controls_w;
        let title_avail = title_w - 2 * size::SECTION_PAD;
        let title = self.items(ReflowSection::Title, title_avail, view);
        if title.iter().any(|i| i.min_w > title_avail) {
            cut.push(ReflowSection::Title);
        }
        if controls_w > body_w {
            cut.push(ReflowSection::Controls);
        }
        if !title.is_empty() || !controls.is_empty() {
            let (t, _) = rows(&title, title_w - 2 * size::SECTION_PAD);
            let c = controls.iter().map(|i| i.h).max().unwrap_or(0);
            sections.push((ReflowSection::Title, t.max(c) + 2 * title_pad));
        }
        let shared_footer = self.tight && self.window != SkinWindow::Main;
        for &section in &FLOW_SECTIONS[2..] {
            if shared_footer && section == ReflowSection::Actions {
                continue;
            }
            let avail = body_w - 2 * size::SECTION_PAD;
            let mut items = self.items(section, avail, view);
            if shared_footer && section == ReflowSection::Composer {
                items.extend(self.items(ReflowSection::Actions, avail, view));
            }
            if items.is_empty() {
                continue;
            }
            if items.iter().any(|i| i.min_w > avail) {
                cut.push(section);
            }
            let (mut h, count) = if section == ReflowSection::Content {
                let h = items.iter().map(|i| i.h).sum::<i32>()
                    + size::GAP * (i32::try_from(items.len()).unwrap_or(1) - 1);
                (h, 1)
            } else {
                rows(&items, avail)
            };
            if section == ReflowSection::Content {
                h = h.max(size::CONTENT_MIN - 2 * size::SECTION_PAD);
            }
            if count > 1 && section != ReflowSection::Composer {
                wrapped.push(section);
            }
            sections.push((section, h + 2 * size::SECTION_PAD));
        }
        let height = self.stacked(&sections) + 2 * size::BODY_PAD;
        Budget {
            height,
            sections,
            wrapped,
            cut,
            view,
        }
    }
}

impl Flow<'_> {
    /// The body less its padding, with the semantic rows inside their
    /// served frame stacks (`skin-reflow.css`).
    fn stacked(&self, sections: &[(ReflowSection, i32)]) -> i32 {
        let sum = |pick: &dyn Fn(ReflowSection) -> bool| {
            sections
                .iter()
                .filter(|s| pick(s.0))
                .map(|s| s.1)
                .sum::<i32>()
        };
        let head = sum(&|s| matches!(s, ReflowSection::Title | ReflowSection::Tabs));
        let foot = sum(&|s| s == ReflowSection::Actions);
        let composer = sum(&|s| s == ReflowSection::Composer);
        let content = sum(&|s| s == ReflowSection::Content);
        let (foot, middle) = if self.tight && self.window != SkinWindow::Main {
            (foot + composer, content)
        } else {
            (foot, content + composer)
        };
        // Each stack reaches from the window's edge; the body starts past
        // the window's inset and its own padding.
        let within = |reach: u16| i32::from(reach) - self.inset() - size::BODY_PAD;
        let (head_room, foot_room) = self
            .stacks
            .map_or((0, 0), |s| (within(s.head), within(s.foot)));
        head.max(head_room) + middle + foot.max(foot_room)
    }
}

/// A mount's box: the shell's own content at its compact floor.
fn mount(window: SkinWindow, n: &ShellNode, avail: i32, tight: bool) -> Option<Item> {
    use rekindle_types::dto::skin_tree::NodeRole;
    use rekindle_types::dto::skin_tree_role::SlotKey;

    use crate::shape::chat_strip;
    let whole = |h| {
        Some(Item {
            w: avail,
            h,
            min_w: 0,
            whole_row: true,
        })
    };
    match n.role {
        NodeRole::Slot(SlotKey::ChatArea) => {
            let layout = if window == SkinWindow::Chat {
                chat_strip::Layout::Reflowed
            } else {
                chat_strip::Layout::Authored
            };
            whole(chat_strip::height(avail, layout) + i32::from(crate::shape::TRANSCRIPT_MINIMUM))
        }
        NodeRole::Slot(SlotKey::TypingNotice) => whole(0),
        NodeRole::Slot(SlotKey::ChatEdit) => Some(Item {
            w: size::EDIT.0,
            min_w: size::EDIT.0,
            h: if tight {
                size::TIGHT_EDIT
            } else {
                size::EDIT.1
            },
            whole_row: false,
        }),
        NodeRole::Views => whole(if tight {
            i32::from(crate::shape::content_minimum(window).1)
        } else {
            size::VIEW_MIN
        }),
        NodeRole::Drag => Some(Item {
            w: size::DRAG_BASIS,
            min_w: size::TARGET,
            h: size::TARGET,
            whole_row: false,
        }),
        _ => None,
    }
}

/// What [`Flow::budget`] finds at a width.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Budget {
    /// The body's block size: its padding and every drawn section, its
    /// head sections and actions grown to the kept frame stacks they lie
    /// within ([`Flow::stacked`]).
    pub height: i32,
    pub sections: Vec<(ReflowSection, i32)>,
    /// Sections (other than the composer) whose items take more than a row.
    pub wrapped: Vec<ReflowSection>,
    /// Sections holding an item wider than the row (cut at its edge).
    pub cut: Vec<ReflowSection>,
    /// The page measured: the tallest, once [`Flow::budget`] has merged.
    pub view: ViewKey,
}

impl Budget {
    /// The taller of two pages, with the rows either page wraps or cuts.
    fn or_taller(self, b: Self) -> Self {
        let (mut keep, other) = if b.height > self.height {
            (b, self)
        } else {
            (self, b)
        };
        let missing = |have: &[ReflowSection], s: &ReflowSection| !have.contains(s);
        let cut: Vec<_> = other
            .cut
            .into_iter()
            .filter(|s| missing(&keep.cut, s))
            .collect();
        let wrapped: Vec<_> = other
            .wrapped
            .into_iter()
            .filter(|s| missing(&keep.wrapped, s))
            .collect();
        keep.cut.extend(cut);
        keep.wrapped.extend(wrapped);
        keep
    }
}

#[path = "reflow_rows_floor.rs"]
mod floor;
pub use floor::{pack_floor, served, usable_height};

#[cfg(test)]
#[path = "reflow_rows_tests.rs"]
mod tests;
