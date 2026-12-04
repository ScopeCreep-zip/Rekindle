//! The #54 role rules (critique triage "A · #54") held over every built-in's
//! every served window and popup, laid at its served minimum: each dynamic
//! name or title is served a nonzero line (T17, T18, BL07, CO17, X01), and
//! each menu title keeps a press over its own box, in one row with its
//! siblings (T14, T20, T21, BL26, H09).

use rekindle_types::dto::skin::{SkinWindow, WindowLayout};
use rekindle_types::dto::skin_action::SkinAction;
use rekindle_types::dto::skin_tree::{NodeRole, ShellNode, SkinNode, SkinTree, WindowButtonKind};

use super::text_box::line_box;
use super::titles::{laid_window, place, popup_window};
use crate::{builtin, serve, validate};

/// A node laid in its window at the minimum: pack, window, node, its box,
/// its parent and its parent's box.
pub(super) struct Laid<'a> {
    pub pack: &'static str,
    pub window: String,
    pub node: &'a SkinNode,
    pub b: [i32; 4],
    pub parent: Option<&'a SkinNode>,
}

fn lay<'a>(
    pack: &'static str,
    window: &str,
    nodes: &'a [SkinNode],
    parent: (Option<&'a SkinNode>, [i32; 4]),
    out: &mut Vec<Laid<'a>>,
) {
    for n in nodes {
        let b = place(n, parent.1);
        out.push(Laid {
            pack,
            window: window.to_owned(),
            node: n,
            b,
            parent: parent.0,
        });
        lay(pack, window, &n.children, (Some(n), b), out);
    }
}

/// Every built-in's served window layouts, each with its pack's id.
pub(super) fn layouts() -> Vec<(&'static str, SkinWindow, WindowLayout)> {
    builtin::PACKS
        .iter()
        .flat_map(|pack| {
            let canonical = validate::run(pack.bytes).unwrap();
            serve::frames(&canonical.bytes, &canonical.address())
                .unwrap()
                .into_iter()
                .map(move |f| (pack.id, f.window, f.layout))
        })
        .collect()
}

/// Every node of `layouts`' trees and popups, laid at its window's minimum.
pub(super) fn laid<'a>(layouts: &'a [(&'static str, SkinWindow, WindowLayout)]) -> Vec<Laid<'a>> {
    let mut out = Vec::new();
    for (pack, window, layout) in layouts {
        let mut trees: Vec<(String, &SkinTree, (i32, i32))> = Vec::new();
        if let Some(t) = layout.tree.as_ref() {
            trees.push((format!("{window:?}"), t, super::target::window(layout)));
        }
        for (name, p) in &layout.popups {
            trees.push((
                format!("{window:?}/{name}"),
                &p.tree,
                popup_window(p, layout.min_height),
            ));
        }
        for (w, t, at) in trees {
            lay(
                pack,
                &w,
                &t.root,
                (None, laid_window(t.outsets, at)),
                &mut out,
            );
        }
    }
    out
}

/// T17, T18, BL07, CO17, X01: every node the shell draws a dynamic name or
/// title in (the user's name, the chat's title, the room's name, the status
/// line) is served a box at least as wide as a few characters and as tall as
/// its line at the window's minimum, so its words are drawn and ellipsize
/// inside it (XGlow's `UserNameField` was 0 px tall: a blank title).
#[test]
fn every_dynamic_name_and_title_is_served_a_line() {
    let layouts = layouts();
    let mut bad = Vec::new();
    let mut seen = 0;
    for l in laid(&layouts) {
        let r = l.node.role;
        if !matches!(
            r,
            NodeRole::NameField | NodeRole::ChatTitle | NodeRole::RoomName | NodeRole::StatusText
        ) {
            continue;
        }
        seen += 1;
        if l.b[2] < 24 || l.b[3] < i32::from(line_box(r)) {
            bad.push(format!(
                "{} {} {} {r:?} {:?}",
                l.pack, l.window, l.node.id, l.b
            ));
        }
    }
    assert!(seen > 20, "{seen} dynamic texts");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Whether boxes `a` and `b` overlap with positive area.
fn meets(a: [i32; 4], b: [i32; 4]) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

/// T14, T20, T21, BL26, H09: every menu title is served a nonzero box and a
/// press that covers it (its own trigger, a part's, or a pressing sibling
/// laid over it), so each title stays with its press target.
#[test]
fn every_menu_title_keeps_its_press_over_its_box() {
    let layouts = layouts();
    let all = laid(&layouts);
    let mut bad = Vec::new();
    let mut seen = 0;
    for l in all.iter().filter(|l| l.node.role == NodeRole::MenuTitle) {
        seen += 1;
        let at = format!("{} {} {} {:?}", l.pack, l.window, l.node.id, l.b);
        if l.b[2] <= 0 || l.b[3] <= 0 {
            bad.push(format!("{at}: no box"));
            continue;
        }
        let own = l.node.presses().next().is_some();
        let over = all.iter().any(|o| {
            o.pack == l.pack
                && o.window == l.window
                && !std::ptr::eq(o.node, l.node)
                && o.node.presses().next().is_some()
                && meets(o.b, l.b)
        });
        if !own && !over {
            bad.push(format!("{at}: no press over it"));
        }
    }
    assert!(seen > 20, "{seen} menu titles");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// BL26, H09: menu titles laid side by side in one bar share their line:
/// siblings whose boxes overlap vertically start on one top and are one
/// height, so their words sit on one baseline.
#[test]
fn sibling_menu_titles_share_their_line() {
    let layouts = layouts();
    let all = laid(&layouts);
    let titles: Vec<&Laid<'_>> = all
        .iter()
        .filter(|l| l.node.role == NodeRole::MenuTitle)
        .collect();
    let mut bad = Vec::new();
    let mut rows = 0;
    for (i, a) in titles.iter().enumerate() {
        for b in &titles[i + 1..] {
            let same = a.pack == b.pack
                && a.window == b.window
                && match (a.parent, b.parent) {
                    (Some(x), Some(y)) => std::ptr::eq(x, y),
                    (None, None) => true,
                    _ => false,
                };
            let overlap = a.b[1] < b.b[1] + b.b[3] && b.b[1] < a.b[1] + a.b[3];
            if !same || !overlap {
                continue;
            }
            rows += 1;
            if a.b[1] != b.b[1] || a.b[3] != b.b[3] {
                bad.push(format!(
                    "{} {}: {} {:?} and {} {:?}",
                    a.pack, a.window, a.node.id, a.b, b.node.id, b.b
                ));
            }
        }
    }
    assert!(rows > 10, "{rows} title pairs");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
/// The first window action `n` or one of its parts runs on a press.
fn window_press(n: &ShellNode) -> Option<WindowButtonKind> {
    n.triggers
        .iter()
        .chain(
            n.children
                .iter()
                .filter(|c| c.role == NodeRole::Part)
                .flat_map(|c| c.triggers.iter()),
        )
        .filter(|t| t.on.pointer())
        .find_map(|t| match t.run {
            SkinAction::Close => Some(WindowButtonKind::Close),
            SkinAction::Minimize => Some(WindowButtonKind::Minimize),
            SkinAction::Maximize => Some(WindowButtonKind::Maximize),
            _ => None,
        })
}

/// T26, BL36: in every reflowed window of every built-in, each caption
/// control (a `WindowButton`, or a button whose press minimizes, maximizes
/// or closes) stands in the controls cluster as a complete icon, and the
/// Host sign it draws is its caption's (its role, else its name), so a
/// close that hides keeps the close sign; the cluster holds nothing else.
#[test]
fn every_caption_control_is_in_the_controls_cluster_with_its_caption_sign() {
    use rekindle_types::dto::skin_reflow::{ReflowSection, ReflowShow};
    use rekindle_types::dto::skin_tree::NodeGlyph as G;
    let mut bad = Vec::new();
    let mut seen = 0;
    for pack in builtin::PACKS {
        let canonical = validate::run(pack.bytes).unwrap();
        let sheet = serve::stylesheet(&canonical.bytes, &canonical.address()).unwrap();
        for shell in &sheet.shells {
            let Some(flow) = &shell.reflow else { continue };
            let mut all = Vec::new();
            shell_nodes(&shell.root, &mut all);
            for r in &flow.nodes {
                let Some(n) = all.iter().find(|n| n.id == r.id) else {
                    continue;
                };
                let at = format!("{} {:?} {}", pack.id, shell.window, r.id);
                let caption = match n.role {
                    NodeRole::WindowButton(k) => Some(k),
                    NodeRole::Button => window_press(n).map(|pressed| {
                        super::roles::caption(&n.id.to_ascii_lowercase()).unwrap_or(pressed)
                    }),
                    _ => None,
                };
                let Some(kind) = caption else {
                    if r.section == ReflowSection::Controls {
                        bad.push(format!("{at}: {:?} in the controls cluster", n.role));
                    }
                    continue;
                };
                seen += 1;
                if r.section != ReflowSection::Controls || r.show != ReflowShow::Icon {
                    bad.push(format!("{at}: {:?} {:?}", r.section, r.show));
                }
                let want = match kind {
                    WindowButtonKind::Close => G::WindowClose,
                    WindowButtonKind::Minimize => G::WindowMinimize,
                    WindowButtonKind::Maximize => G::WindowMaximize,
                };
                if r.glyph.is_some_and(|g| g != want) {
                    bad.push(format!(
                        "{at}: draws {:?}, its caption is {kind:?}",
                        r.glyph
                    ));
                }
            }
        }
    }
    assert!(seen > 40, "{seen} caption controls");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Every node of `nodes`, depth first.
fn shell_nodes<'a>(nodes: &'a [ShellNode], out: &mut Vec<&'a ShellNode>) {
    for n in nodes {
        out.push(n);
        shell_nodes(&n.children, out);
    }
}
/// X03, T9, BL09, X04 (ADR 0024's sectioned frame): in every reflowed
/// window of every built-in the header roles (the drag strip, title bar,
/// logo, menu bar and titles, the user's name and status, the chat title)
/// stand in the title section, the views and transcript in the content
/// section, the composer's slots in the composer section; each drawn node
/// keeps its section by role, whatever the pack nests it in.
#[test]
fn every_reflowed_role_keeps_its_section() {
    use rekindle_types::dto::skin_reflow::{ReflowSection as S, ReflowShow};
    use rekindle_types::dto::skin_tree::SlotKey;
    let mut bad = Vec::new();
    let mut seen = 0;
    for pack in builtin::PACKS {
        let canonical = validate::run(pack.bytes).unwrap();
        let sheet = serve::stylesheet(&canonical.bytes, &canonical.address()).unwrap();
        for shell in &sheet.shells {
            let Some(flow) = &shell.reflow else { continue };
            let mut all = Vec::new();
            shell_nodes(&shell.root, &mut all);
            for r in flow.nodes.iter().filter(|r| r.show != ReflowShow::None) {
                let Some(n) = all.iter().find(|n| n.id == r.id) else {
                    continue;
                };
                let want = match n.role {
                    NodeRole::Drag
                    | NodeRole::TitleBar
                    | NodeRole::Logo
                    | NodeRole::MenuBar
                    | NodeRole::MenuTitle
                    | NodeRole::NameField
                    | NodeRole::ChatTitle
                    | NodeRole::StatusText
                    | NodeRole::StatusList => S::Title,
                    NodeRole::WindowButton(_) => S::Controls,
                    NodeRole::Views | NodeRole::View(_) | NodeRole::Slot(SlotKey::ChatArea) => {
                        S::Content
                    }
                    // The authored toolbar mount stays out of the compact flow.
                    NodeRole::Slot(SlotKey::DirectChatToolbar) => S::Frame,
                    NodeRole::Slot(_) => S::Composer,
                    _ => continue,
                };
                seen += 1;
                if r.section != want {
                    bad.push(format!(
                        "{} {:?} {} {:?}: {:?}, not {want:?}",
                        pack.id, shell.window, r.id, n.role, r.section
                    ));
                }
            }
        }
    }
    assert!(seen > 200, "{seen} nodes");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// BL12, CO12: every control a pack lays (a node a press runs on, or a
/// field) keeps its served target inside its window at the minimum, so no
/// action pill's paint or hitbox crosses the frame (Onyx's action bar ran
/// past the main window's right edge).
#[test]
fn every_control_target_lies_inside_its_window() {
    let layouts = layouts();
    let all = laid(&layouts);
    let mut bad = Vec::new();
    let mut seen = 0;
    for (pack, window, layout) in &layouts {
        let mut trees: Vec<(String, &SkinTree, (i32, i32))> = Vec::new();
        if let Some(t) = layout.tree.as_ref() {
            trees.push((format!("{window:?}"), t, super::target::window(layout)));
        }
        for (name, p) in &layout.popups {
            trees.push((
                format!("{window:?}/{name}"),
                &p.tree,
                popup_window(p, layout.min_height),
            ));
        }
        for (w, _, (ww, wh)) in trees {
            for l in all.iter().filter(|l| l.pack == *pack && l.window == w) {
                let n = l.node;
                if n.presses().next().is_none()
                    || n.role == NodeRole::Part
                    || n.resize_edge().is_some()
                {
                    continue;
                }
                seen += 1;
                let t = n.target.as_ref().map_or(l.b, |t| {
                    [l.b[0] + t.area[0], l.b[1] + t.area[1], t.area[2], t.area[3]]
                });
                if t[0] < 0 || t[1] < 0 || t[0] + t[2] > ww || t[1] + t[3] > wh {
                    bad.push(format!(
                        "{pack} {w} {} {:?} target {t:?} in {ww}x{wh}",
                        n.id, n.role
                    ));
                }
            }
        }
    }
    assert!(seen > 200, "{seen} controls");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// T19, G10: every built-in's composer slot is served, at its window's
/// minimum, an aperture with room for one text line (the 14 px label line
/// and the field's 2 px border on each side) and a usable width.
#[test]
fn every_composer_aperture_holds_a_text_line() {
    use rekindle_types::dto::skin_tree::SlotKey;
    let layouts = layouts();
    let mut bad = Vec::new();
    let mut seen = 0;
    for l in laid(&layouts)
        .iter()
        .filter(|l| l.node.role == NodeRole::Slot(SlotKey::ChatEdit))
    {
        seen += 1;
        if l.b[3] < i32::from(line_box(l.node.role)) + 4 || l.b[2] < 120 {
            bad.push(format!("{} {} {} {:?}", l.pack, l.window, l.node.id, l.b));
        }
    }
    assert!(seen >= 10, "{seen} composers");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
