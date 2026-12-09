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
use rekindle_types::dto::skin_reflow::{
    ReflowBudget, ReflowNode, ReflowRow, ReflowSection, ReflowShow, SkinReflow,
};
use rekindle_types::dto::skin_tree::ShellNode;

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
    /// The kept frame stacks the head sections and actions lie within.
    pub stacks: Option<rekindle_types::dto::skin_reflow::ReflowStacks>,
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
        stacks: reflow.stacks,
    }
}

#[path = "reflow_rows_size.rs"]
pub mod size;

/// An item's box at `avail`, and whether it starts a row of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Item {
    w: i32,
    h: i32,
    whole_row: bool,
}

fn text_width(words: &str) -> i32 {
    let chars = i32::try_from(words.chars().count()).unwrap_or(i32::MAX / 100);
    (chars * size::ADVANCE_TENTHS + 9) / 10 + 2 * size::LABEL_PAD
}

/// Whether a Text node draws a box (`[role=button|menuitem|tab]`).
fn bordered(n: &ShellNode) -> bool {
    matches!(
        kind(n).as_str(),
        "button" | "tab" | "menuTitle" | "knob" | "windowButton"
    ) || presses(n)
}

/// Whether the node is hidden at rest: shown with another view than the
/// friends list (the buddy list opens on it), or a talking state, whose
/// parts are off their page while no one talks.
fn hidden(n: &ShellNode) -> bool {
    n.shows_with
        .is_some_and(|v| v != rekindle_types::dto::skin_tree_role::ViewKey::Friends)
        || kind(n) == "talkingState"
}

/// Greedy rows of `items` in `avail` px: their height (rows and gaps).
fn rows(items: &[Item], avail: i32) -> (i32, usize) {
    let (mut height, mut line_w, mut line_h, mut count) = (0, 0, 0, 0usize);
    for it in items {
        let w = it.w.min(avail);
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
    fn item(&self, n: &ShellNode, avail: i32) -> Option<Item> {
        let r = self.served.get(n.id.as_str())?;
        if hidden(n) {
            return None;
        }
        let words = r
            .label
            .clone()
            .or_else(|| n.label.as_ref().map(|l| l.text.clone()))
            .unwrap_or_default();
        let one = |w, h| {
            Some(Item {
                w,
                h,
                whole_row: false,
            })
        };
        match r.show {
            ReflowShow::None | ReflowShow::Cover => None,
            ReflowShow::Text => {
                let b = if bordered(n) { 2 * size::BORDER } else { 0 };
                one(text_width(&words) + b, size::TARGET + b)
            }
            ReflowShow::Icon => {
                let (w, h) = r.art.as_ref().map_or((0, 0), |a| {
                    (i32::from(a.normal.width), i32::from(a.normal.height))
                });
                one(w.max(size::TARGET), h.max(size::TARGET))
            }
            ReflowShow::Group => {
                // A child standing in a section of its own (a window
                // control in the title bar) is drawn there, not here.
                let kids: Vec<Item> = n
                    .children
                    .iter()
                    .filter(|c| !self.stands(c))
                    .filter_map(|c| self.item(c, avail))
                    .collect();
                if kids.is_empty() {
                    return None;
                }
                // A paged group (a `ControlGroupId`: call, answer, cancel,
                // leave) shows one page at a time, chosen by the app's
                // state: it needs its largest page.
                if n.control_group.is_some() {
                    let w = kids.iter().map(|k| k.w).max().unwrap_or(0).min(avail);
                    let h = kids.iter().map(|k| k.h).max().unwrap_or(0);
                    return one(w, h);
                }
                let natural = kids.iter().map(|k| k.w).sum::<i32>()
                    + size::GAP * (i32::try_from(kids.len()).unwrap_or(1) - 1);
                let w = natural.min(avail);
                one(w, rows(&kids, w).0)
            }
            ReflowShow::Mount => {
                if let Some(art) = &r.art {
                    one(
                        i32::from(art.normal.width).max(size::TARGET),
                        i32::from(art.normal.height).clamp(size::TARGET, self.edit_height()),
                    )
                } else {
                    mount(self.window, n, avail, self.tight)
                }
            }
        }
    }

    fn edit_height(&self) -> i32 {
        if self.tight {
            size::TIGHT_EDIT
        } else {
            size::EDIT.1
        }
    }

    fn stands(&self, n: &ShellNode) -> bool {
        self.sections
            .iter()
            .any(|(_, ns)| ns.iter().any(|m| m.id == n.id))
    }

    fn items(&self, section: ReflowSection, avail: i32) -> Vec<Item> {
        self.sections
            .iter()
            .find(|(s, _)| *s == section)
            .map_or_default(|(_, ns)| ns.iter().filter_map(|n| self.item(n, avail)).collect())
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

    /// The flow's rows at window width `width`: each drawn section's block
    /// size, in order, and the body's whole block size (its padding and
    /// every section), and the sections whose items wrap past one row.
    #[must_use]
    pub fn budget(&self, width: i32) -> Budget {
        let body_w = width - 2 * self.inset() - 2 * size::BODY_PAD;
        let mut sections = Vec::new();
        let mut wrapped = Vec::new();
        let mut cut = Vec::new();

        let title_pad = if self.tight {
            size::TIGHT_TITLE_PAD
        } else {
            size::SECTION_PAD
        };
        let controls = self.items(ReflowSection::Controls, body_w);
        let controls_w = if controls.is_empty() {
            0
        } else {
            controls.iter().map(|i| i.w).sum::<i32>()
                + size::GAP * (i32::try_from(controls.len()).unwrap_or(1) - 1)
                + 2 * size::SECTION_PAD
        };
        let title_w = body_w - controls_w;
        let title = self.items(ReflowSection::Title, title_w - 2 * size::SECTION_PAD);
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
            let mut items = self.items(section, avail);
            if shared_footer && section == ReflowSection::Composer {
                items.extend(self.items(ReflowSection::Actions, avail));
            }
            if items.is_empty() {
                continue;
            }
            if section != ReflowSection::Tabs {
                cut.extend(items.iter().filter(|i| i.w > avail).map(|_| section));
            }
            let (mut h, count) = if section == ReflowSection::Tabs {
                // One row that scrolls across (`skin-reflow.css`): tabs
                // never wrap, and a tab past the edge scrolls into view.
                (items.iter().map(|i| i.h).max().unwrap_or(0), 1)
            } else if section == ReflowSection::Content {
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
        // The compact status input has no border (skin-tree.css) and
        // takes the same 24 px line as its picker.
        NodeRole::StatusText => Some(Item {
            w: text_width("Status"),
            h: size::TARGET,
            whole_row: false,
        }),
        _ if kind(n) == "drag" => Some(Item {
            w: size::DRAG_BASIS,
            h: size::TARGET,
            whole_row: false,
        }),
        _ => Some(Item {
            w: text_width("Send") + 2 * size::BORDER,
            h: size::TARGET + 2 * size::BORDER,
            whole_row: false,
        }),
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
}

/// The budget the Host serves at `width` ([`ReflowBudget`]), for the
/// shell's drift check against the laid body. Its content row is raised
/// to the Host's content minimum ([`content_short`]), as the floor is
/// decided from ([`usable_height`]): the served budget describes the body
/// the floor holds, so a window at its floor lays its budget exactly
/// (Linux #83: Classic's community budgeted 122 px of content while its
/// floor, 667 px tall, laid 508).
#[must_use]
pub fn served(
    flow: &Flow<'_>,
    window: rekindle_types::dto::skin::SkinWindow,
    width: u16,
) -> ReflowBudget {
    let b = flow.budget(i32::from(width));
    let short = content_short(&b, window);
    let px = |v: i32| u16::try_from(v.max(0)).unwrap_or(u16::MAX);
    ReflowBudget {
        width,
        height: px(b.height + short),
        sections: b
            .sections
            .iter()
            .map(|&(section, h)| ReflowRow {
                section,
                height: px(if section == ReflowSection::Content {
                    h + short
                } else {
                    h
                }),
            })
            .collect(),
    }
}

/// How far the budget's content section falls below the Host's
/// [`content_minimum`](crate::shape::content_minimum) height for `window`
/// (with its section padding), 0 where it holds it.
fn content_short(b: &Budget, window: rekindle_types::dto::skin::SkinWindow) -> i32 {
    let (_, content_h) = crate::shape::content_minimum(window);
    let content = b
        .sections
        .iter()
        .find(|s| s.0 == ReflowSection::Content)
        .map_or(0, |s| s.1);
    (i32::from(content_h) + 2 * size::SECTION_PAD - content).max(0)
}

/// Whether the tabs stand on one row (they never wrap, lead ruling).
#[must_use]
pub fn tabs_on_one_row(b: &Budget) -> bool {
    !b.wrapped.contains(&ReflowSection::Tabs)
}

/// The height a usable flow needs at this width, including content and
/// grip insets. A usable flow keeps the aperture and every row in bounds.
#[must_use]
pub fn usable_height(
    flow: &Flow<'_>,
    window: rekindle_types::dto::skin::SkinWindow,
    width: u16,
) -> Option<u16> {
    let content_w = i32::from(crate::shape::content_minimum(window).0);
    let room = 2 * (flow.inset() + size::BODY_PAD + size::SECTION_PAD);
    // Tight chat chrome wraps into a 352 px pane, including between the
    // community's fixed rails. The whole window still keeps its kind's
    // content minimum across.
    let aperture = if flow.tight && window != SkinWindow::Main {
        content_w - size::TIGHT_CONVERSATION_REDUCTION
    } else {
        content_w
    };
    if i32::from(width) < content_w.max(aperture + room) {
        return None;
    }
    let b = flow.budget(i32::from(width));
    if !b.cut.is_empty() || !tabs_on_one_row(&b) {
        return None;
    }
    u16::try_from(b.height + content_short(&b, window) + 2 * flow.inset()).ok()
}

/// The narrowest usable reflow within the authored minimum and smaller on
/// at least one axis (ADR 0024). If no such size fits, use the authored minimum.
#[must_use]
pub fn pack_floor(
    window: rekindle_types::dto::skin::SkinWindow,
    authored: (u16, u16),
    flow: &Flow<'_>,
) -> (u16, u16) {
    let max_width = authored.0.saturating_sub(u16::from(!flow.tight));
    (0..=max_width)
        .find_map(|w| {
            let h = usable_height(flow, window, w)?;
            (h <= authored.1 && (w < authored.0 || h < authored.1)).then_some((w, h))
        })
        .unwrap_or(authored)
}

#[cfg(test)]
#[path = "reflow_rows_tests.rs"]
mod tests;
