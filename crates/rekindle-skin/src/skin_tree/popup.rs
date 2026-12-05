//! The popups a window's tiles launch (plan SK2 P1, design §2.3: "`<Popup>`
//! children of `LaunchSkin` become `windows.<popup>.tree` entries"). Each
//! popup tile of the pack's `<Popups>` that a node's `LaunchPopup` names is
//! laid by the same walk as the window's own tree, in its own box: its
//! component's `DefaultWidth` (else `MinWidth`) wide, its `X` resolved
//! against the launching window's top-level tiles or the window itself
//! (Symbiosis's `MainInfoViewPopup` `X="MainWindow.Right-13"`,
//! `Popups.xml:10`; Classic's `X="MainRightOuterEdge.RIGHT"`,
//! `xfirepopups.xml:2`), and its `Y` with the component's `ResizeY`
//! stretched in the window's height (`IndentTop="23" IndentBottom="23"`).
//! A `LaunchPopup` naming a tile the pack's `<Popups>` lacks refuses the
//! pack, like an unknown grip.

use std::collections::BTreeSet;

use rekindle_types::dto::skin::{
    Insets, PopupAnchor, PopupEdge, PopupLayout, SkinError, SkinRule, WindowLayout, WindowSizeHints,
};
use rekindle_types::dto::skin_action::SkinAction;
use rekindle_types::dto::skin_tree::{Anchor, NodeRole, NodeSpan, SkinNode, SkinTree};

use super::anchor::{axis, Sibs, Sizes, X, Y};
use super::clip::{clip, Art, Images};
use super::import::{bad, limit_of, Files, Walk};
use super::passes::{pages, qualify};
use crate::import::tree::Node;
use crate::import::ImportError;

/// Every popup name a node of `nodes` launches.
fn launched(nodes: &[SkinNode], out: &mut BTreeSet<String>) {
    for n in nodes {
        for t in &n.triggers {
            if let SkinAction::LaunchPopup(p) = &t.run {
                out.insert(p.popup.clone());
            }
        }
        launched(&n.children, out);
    }
}

/// `span` (laid in the pack's box, the window less `before`/`after`) in
/// the whole window's coordinates.
fn in_window(span: NodeSpan, before: u16, after: u16) -> NodeSpan {
    let (b, a) = (before.cast_signed(), after.cast_signed());
    match span {
        NodeSpan::Fixed {
            at: Anchor::Start(o),
            size,
        } => NodeSpan::Fixed {
            at: Anchor::Start(o.saturating_add(b)),
            size,
        },
        NodeSpan::Fixed {
            at: Anchor::End(o),
            size,
        } => NodeSpan::Fixed {
            at: Anchor::End(o.saturating_add(a)),
            size,
        },
        NodeSpan::Fixed { at, size } => NodeSpan::Fixed { at, size },
        NodeSpan::Stretch { start, end } => NodeSpan::Stretch {
            start: start.saturating_add(b),
            end: end.saturating_add(a),
        },
        share @ NodeSpan::Share { .. } => share.share_through(0, |f| in_window(f, before, after)),
    }
}

/// The popup's left side from its `X` span in window coordinates.
fn anchor_of(name: &str, x: &NodeSpan) -> Result<PopupAnchor, ImportError> {
    let x = x.clone();
    match x {
        NodeSpan::Fixed {
            at: Anchor::Start(o),
            ..
        } => Ok(PopupAnchor {
            edge: PopupEdge::Left,
            offset: o,
        }),
        NodeSpan::Fixed {
            at: Anchor::End(o),
            size,
        } => Ok(PopupAnchor {
            edge: PopupEdge::Right,
            offset: o
                .checked_add(size.cast_signed())
                .and_then(i16::checked_neg)
                .ok_or_else(|| bad(format!("{name}: X out of range")))?,
        }),
        _ => Err(bad(format!("{name}: a popup's X is a fixed edge"))),
    }
}

/// Lays popup tile `tile` beside the window `parent` walked.
fn lay(
    parent: &Walk<'_>,
    (tile, own, window_name): (&Node, Option<&Node>, &str),
    (outsets, sibs): (Insets, &Sibs),
    built: &mut (WindowLayout, Files),
) -> Result<(String, PopupLayout), ImportError> {
    let name = tile.attr_ci("Name").unwrap_or_default().trim().to_owned();
    let by_name = own.map_or_else(
        || parent.by_name.clone(),
        |c| {
            let mut m = std::collections::BTreeMap::new();
            for n in crate::import::xfire_xml::descendants(c, "Component") {
                if let Some(k) = n.attr_ci("Name") {
                    m.entry(k.to_ascii_lowercase()).or_insert(n);
                }
            }
            m
        },
    );
    let comp = tile
        .attr_ci("Component")
        .and_then(|c| by_name.get(&c.to_ascii_lowercase()).copied());
    let min_width = limit_of(comp, "MinWidth").unwrap_or(0);
    // `MinWidth` is the narrowest the window ever is, so a `DefaultWidth`
    // below it never shows: XGlow's `[XGlowInfoSkin]` `DefaultWidth=100`
    // `MinWidth=175` (`XGlowInfoSkin.ini:3,5`) is 175 wide, which puts its
    // `Voice`/`Join` (`X=Bump.LEFT` `X=-55`, `X=Bump.RIGHT` `X=3`,
    // `XGlowInfoSkin.ini:82-94`) either side of the centred `Bump`.
    let width = limit_of(comp, "DefaultWidth").map_or(min_width, |w| w.max(min_width));
    if width == 0 {
        return Err(bad(format!("{name}: a popup with no width")));
    }
    let min_height = limit_of(comp, "MinHeight").unwrap_or(0);
    let mut placed = tile.clone();
    if let (None, Some(v)) = (
        tile.attr_ci("ResizeY"),
        comp.and_then(|c| c.attr_ci("ResizeY")),
    ) {
        placed.attrs.insert("ResizeY".to_owned(), v.to_owned());
    }
    let mut refs = sibs.clone();
    let whole = (
        NodeSpan::Stretch {
            start: -outsets.left.cast_signed(),
            end: -outsets.right.cast_signed(),
        },
        NodeSpan::Stretch {
            start: -outsets.top.cast_signed(),
            end: -outsets.bottom.cast_signed(),
        },
    );
    // The launching window by any name the packs give it: its root tile's
    // component (and name, below), or the engine's own window names. A
    // chat window's popup names the window as its pack copied it (Onyx's
    // `ChatInfoPopup` `X="MainWindow.RIGHT-4"`, `popups.xml:20`, launched
    // from `OnyxChatWindow`; Symbiosis's `ChatWindow.Right-13` from its
    // `ChatMainWindow`), and Xfire's loader, which refuses an anchor tile
    // it cannot find (xSLIMFIRE's NOTICE), loaded both.
    refs.insert(window_name.to_ascii_lowercase(), whole.clone());
    for alias in ["mainwindow", "chatwindow"] {
        if !refs.spans.contains_key(alias) {
            refs.insert(alias.to_owned(), whole.clone());
        }
    }
    let both = (&refs, &Sizes::new());
    let x = in_window(
        axis(&placed, &X, width, None, (false, true), both)?,
        outsets.left,
        outsets.right,
    );
    let y = in_window(
        axis(&placed, &Y, min_height, None, (false, true), both)?,
        outsets.top,
        outsets.bottom,
    );
    let mut walk = Walk {
        window: parent.window,
        by_name,
        piece: parent.piece,
        files: Files::new(),
        images: Images::new(),
        groups: Vec::new(),
        popups: parent.popups.clone(),
        group_ids: parent.group_ids.clone(),
        prefix: format!("{}-", name.to_ascii_lowercase()),
    };
    let mut tree = SkinTree {
        restored_status_controls: Vec::new(),
        outsets: Insets {
            top: 0,
            right: 0,
            bottom: 0,
            left: 0,
        },
        root: walk.walk(tile, None, &Sibs::new(), &[])?,
    };
    let held = super::content::hold(&mut tree);
    pages(&mut tree.root, &walk.groups);
    qualify(&mut tree.root);
    let mut art = Art {
        window: walk.window,
        images: &mut walk.images,
        files: &mut walk.files,
    };
    clip(&mut tree.root, ((None, None), [Some(0); 2]), &mut art)?;
    super::content::restore(&mut tree, held)?;
    built.1.extend(walk.files);
    let layout = PopupLayout {
        anchor: anchor_of(&name, &x)?,
        width,
        min_width,
        min_height,
        y,
        tree,
    };
    Ok((name, layout))
}

/// Adds to `built` every popup a node of `tree` launches, each laid from
/// the pack's `<Popups>` tile of that name.
///
/// # Errors
/// A launched popup the pack's `<Popups>` lacks, or what laying it returns.
pub(super) fn add(
    parent: &Walk<'_>,
    (layout, components): (&Node, &[Node]),
    tree: &SkinTree,
    built: &mut (WindowLayout, Files),
) -> Result<(), ImportError> {
    let mut names = BTreeSet::new();
    launched(&tree.root, &mut names);
    let sibs: Sibs = tree
        .root
        .iter()
        .map(|n| (n.id.to_ascii_lowercase(), (n.x.clone(), n.y.clone())))
        .collect();
    let window_name = layout.attr_ci("Component").unwrap_or("MainWindow");
    for name in names {
        let (tile, own) = popup_tile(components, &name).ok_or_else(|| {
            bad(format!(
                "{name}: launched, not a tile of the pack's <Popups>"
            ))
        })?;
        let (key, popup) = lay(
            parent,
            (tile, own, window_name),
            (tree.outsets, &sibs),
            built,
        )?;
        built.0.popups.insert(key, popup);
    }
    Ok(())
}

/// The `<Popups>` tile named `name` among the pack's `components`, and the
/// components of its own `<Popups>` when it carries them (an INI popup is
/// its own file, its sections its own components: [`crate::import::
/// xfire_ini::title::popup`]); `None` there means the pack's components.
fn popup_tile<'a>(components: &'a [Node], name: &str) -> Option<(&'a Node, Option<&'a Node>)> {
    components
        .iter()
        .filter(|n| n.name.eq_ignore_ascii_case("Popups"))
        .find_map(|p| {
            let tile = p.children_named("Tile").find(|t| {
                t.attr_ci("Name")
                    .is_some_and(|n| n.trim().eq_ignore_ascii_case(name))
            })?;
            Some((tile, p.children_named("Components").next()))
        })
}

/// The frame a popup's tree is laid and checked in: its own box at its
/// smallest, no frame tiles. Its height is its `y` span in the launching
/// window at that window's smallest (`window_min_height`), never below the
/// popup's own `MinHeight`: the popup stretches with its window
/// (`ResizeY="100"`), so SimpleX's `[Infoskin]` `MinHeight=100` never
/// holds its 126 px top row alone (`Infoskin.ini:5,69-76`).
#[must_use]
pub fn frame(popup: &PopupLayout, window_min_height: u16) -> WindowLayout {
    let spanned = popup.y.place(i32::from(window_min_height)).1;
    let min_height = u16::try_from(spanned).unwrap_or(0).max(popup.min_height);
    let none = Insets {
        top: 0,
        right: 0,
        bottom: 0,
        left: 0,
    };
    WindowLayout {
        outsets: none,
        content: none,
        min_width: popup.width,
        min_height,
        size_hints: WindowSizeHints::default(),
        tiles: Vec::new(),
        title: None,
        tree: None,
        popups: std::collections::BTreeMap::new(),
    }
}

/// Checks `layout`'s popups: each tree by the window tree's rules, and
/// every `LaunchPopup` of the window's tree naming one of them.
///
/// # Errors
/// The first popup tree rule broken, or a launch of a popup `layout` lacks.
pub fn check(
    field: &str,
    layout: &WindowLayout,
    images: &std::collections::BTreeMap<String, Vec<u8>>,
) -> Result<(), SkinError> {
    let mut names = BTreeSet::new();
    if let Some(tree) = &layout.tree {
        launched(&tree.root, &mut names);
    }
    if let Some(missing) = names.iter().find(|n| !layout.popups.contains_key(*n)) {
        let at = format!("{field}.popups.{missing}");
        return Err(SkinError::new(
            &at,
            SkinRule::BadValue {
                field: at.clone(),
                expected: "a popup the window's LaunchPopup names".to_owned(),
            },
        ));
    }
    let views: BTreeSet<NodeRole> = layout
        .tree
        .iter()
        .flat_map(|t| t.boxes(0, 0))
        .map(|(n, _)| n.role)
        .filter(|r| matches!(r, NodeRole::View(_)))
        .collect();
    for (name, popup) in &layout.popups {
        let at = format!("{field}.popups.{name}.tree");
        let laid = frame(popup, layout.min_height);
        super::validate::check_in(&at, &popup.tree, &laid, images, &views)?;
    }
    Ok(())
}
