//! The tree importer's anchors, resolved from pack XML (plan SK2-S1):
//! parent-relative names, siblings in any order, justified and centred
//! tiles, capped stretches and the roles a tile's component gives it.

use std::collections::BTreeMap;

use rekindle_image::RgbaImage;
use rekindle_types::dto::skin::{SkinWindow, WindowLayout};
use rekindle_types::dto::skin_action::{EngineView, NodeTrigger, SkinAction, SkinEvent};
use rekindle_types::dto::skin_tree::{Anchor, NodeRole, NodeSpan, SkinNode, SkinTree, ViewKey};

use super::roles::{role, Facts, Role};
use super::tests::{fixed, good, layout, ON};
use super::{css, import};
use crate::import::tree::parse;

/// Classic v3's title tiles (`xfiremainwindow.xml:2-12`) and a views box.
const CLASSIC: &[u8] = br#"<Tile Name="XfireMainWindow" Component="MainWindow">
<Tile Name="MainTitleBar" Z="4" X="0" Y="0" IndentLeft="14" IndentRight="13+14" ResizeX="100" Component="MainTitleBar">
<Tile Name="XfireLogo" X="20" Y="20" Component="XfireLogo"/>
<Tile Name="UserNameField" X="XfireLogo.RIGHT+6" Y="XfireLogo.TOP+2" ResizeX="100" IndentRight="48" Component="UserNameField">
<Tile Name="UserNameText" X="13" Y="0" ResizeX="100" IndentRight="13" Component="UserNameText"/></Tile>
<Tile Name="CloseBox" X="UserNameField.RIGHT+1" Y="UserNameField.TOP" Component="CloseBox"/>
</Tile>
<Tile Name="TabbedControl" X="7" Y="MainTitleBar.BOTTOM" IndentTop="9" IndentBottom="20+3" IndentRight="6" ResizeX="100" ResizeY="100" Component="TabbedControl">
<Tile Name="BuddyView" ResizeX="100" ResizeY="100" Component="BuddyView"/></Tile>
</Tile>"#;

const PARTS: &[u8] = br#"<Components>
<Component Name="MainTitleBar"><Images State="Normal"><Image Type="Middle">bar-300x50</Image></Images></Component>
<Component Name="XfireLogo"><Images State="Normal"><Image Type="Middle">logo-40x30</Image></Images></Component>
<Component Name="CloseBox"><Images State="Normal"><Image Type="Middle">close-18x16</Image></Images></Component>
</Components>"#;

fn piece(path: &str) -> RgbaImage {
    let (w, h) = path
        .rsplit_once('-')
        .and_then(|(_, d)| d.split_once('x'))
        .unwrap();
    RgbaImage::from_pixel(w.parse().unwrap(), h.parse().unwrap(), ON)
}

pub(super) fn imported(xml: &[u8]) -> Result<(WindowLayout, SkinTree), crate::import::ImportError> {
    imported_with(xml, PARTS)
}

fn imported_with(
    xml: &[u8],
    parts: &[u8],
) -> Result<(WindowLayout, SkinTree), crate::import::ImportError> {
    let main = parse("main.xml", xml).unwrap();
    let parts = parse("parts.xml", parts).unwrap();
    let mut built = (layout(None), BTreeMap::new());
    import::add(
        SkinWindow::Main,
        &main,
        std::slice::from_ref(&parts),
        |path, _| Ok(piece(path)),
        &[],
        &mut built,
    )?;
    let tree = built.0.tree.clone().unwrap();
    Ok((built.0, tree))
}

#[test]
fn classic_anchors_resolve_parent_relative() {
    let (l, tree) = imported(CLASSIC).unwrap();
    let bar = &tree.root[0];
    assert_eq!(bar.role, NodeRole::Drag);
    assert_eq!(bar.x, NodeSpan::Stretch { start: 14, end: 27 });
    let [logo, name, close] = &bar.children[..] else {
        panic!("{:?}", bar.children)
    };
    assert_eq!((logo.role, logo.x.clone()), (NodeRole::Logo, fixed(20, 40)));
    // `X="XfireLogo.RIGHT+6"`: 20 + 40 + 6.
    assert_eq!(
        (name.role, name.x.clone()),
        (
            NodeRole::NameField,
            NodeSpan::Stretch { start: 66, end: 48 }
        )
    );
    assert_eq!(name.y, fixed(22, 0));
    assert_eq!(name.children[0].role, NodeRole::Part);
    // `X="UserNameField.RIGHT+1"`: the stretching sibling's right inset, less 1, less its width.
    assert_eq!(
        close.x,
        NodeSpan::Fixed {
            at: Anchor::End(29),
            size: 18
        }
    );
    assert!(close.art.is_some());
    // The views box is the content: 7 left, 50 + 9 top, 6 right, 23 bottom.
    let c = l.content;
    assert_eq!((c.left, c.top, c.right, c.bottom), (7, 59, 6, 23));
}

#[test]
fn rule_1_an_unknown_component_without_art_is_refused() {
    let xml = br#"<Tile Name="W" Component="MainWindow"><Tile Name="Mystery" Component="Mystery"/></Tile>"#;
    let e = imported(xml).unwrap_err();
    assert!(e.to_string().contains("has no role"), "{e}");
}

/// SKC3: siblings are laid per axis in dependency order: a tile anchored
/// on y to a later tile that is anchored on x through it is laid (GlazeX's
/// chat `UserNameField` / `MinimizeBox` / `CloseBox`); a cycle on one axis
/// stays refused.
#[test]
fn anchors_resolve_per_axis_in_dependency_order() {
    let xml = br#"<Tile Name="W" Component="MainWindow"><Tile Name="UserNameField" X="10" Y="CloseBox.TOP" Component="UserNameField"/><Tile Name="MinimizeBox" X="UserNameField.RIGHT+2" Y="UserNameField.TOP" Component="MinimizeBox"/><Tile Name="CloseBox" X="MinimizeBox.RIGHT+2" Y="6" Component="CloseBox"/></Tile>"#;
    let kids = root_of(xml);
    assert_eq!(kids[0].y, fixed(6, 0));
    assert_eq!(kids[1].y, fixed(6, 0));
    assert_eq!(kids[2].y, fixed(6, 16));
    let cycle = br#"<Tile Name="W" Component="MainWindow"><Tile Name="MinimizeBox" X="CloseBox.RIGHT" Component="MinimizeBox"/><Tile Name="CloseBox" X="MinimizeBox.RIGHT" Component="CloseBox"/></Tile>"#;
    let e = imported(cycle).unwrap_err();
    assert!(e.to_string().contains("placed before it"), "{e}");
}

#[test]
fn rule_2_an_anchor_that_does_not_resolve_is_refused() {
    let xml = br#"<Tile Name="W" Component="MainWindow"><Tile Name="CloseBox" X="Nowhere.RIGHT+1" Component="CloseBox"/></Tile>"#;
    let e = imported(xml).unwrap_err();
    assert!(
        e.to_string().contains("no tile Nowhere placed before it"),
        "{e}"
    );
}

/// Plan SK7 (replacing the `::before` hit area, same promise: a 24 px
/// target): CloseBox (18x16 at right 4, top 4) is its served 24x24 target
/// box, grown 3 px each side and shifted inward (down) at the top edge, its
/// art kept 18x16 inside by the border; no node draws a pseudo hit area.
#[test]
fn css_lays_one_rule_per_node_with_its_target_box() {
    let mut l = layout(Some(SkinTree {
        restored_status_controls: Vec::new(),
        outsets: rekindle_types::dto::skin::Insets {
            top: 0,
            right: 0,
            bottom: 0,
            left: 0,
        },
        root: good(),
    }));
    super::target::nodes(&mut l);
    let tree = l.tree.clone().unwrap();
    let out = css::tree_css(".app-frame", &tree, &l, &BTreeMap::new(), "x").unwrap();
    assert_eq!(
        out.matches(" {\n    position: absolute;").count(),
        6,
        "{out}"
    );
    assert!(out.contains("[data-skin-node=\"CloseBox\"] {\n    position: absolute; right: 4px; width: 18px; top: 4px; height: 16px; z-index: 0; box-sizing: border-box; margin: -4px -3px -4px -3px; border: solid transparent; border-width: 4px 3px 4px 3px; width: 24px; height: 24px;"), "{out}");
    assert!(!out.contains("::before"), "{out}");
    // Lead decision 3: the views node draws opaque over the window art.
    assert!(out.contains("[data-skin-node=\"Views\"] {\n    position: absolute; left: 10px; right: 10px; top: 40px; bottom: 60px; z-index: 0; background-color: var(--color-xfire-bg-dark);"), "{out}");
}

fn root_of(xml: &[u8]) -> Vec<SkinNode> {
    imported(xml).unwrap().1.root
}

/// Symbiosis's `ResizeTop` `IndentRight="ResizeGripperTR.Width+13"` names
/// the tile after it: tiles are placed in as many passes as they need.
#[test]
fn a_reference_to_a_later_sibling_resolves() {
    let kids = root_of(
        br#"<Tile Name="W" Component="MainWindow">
<Tile Name="MainTitleBar" ResizeX="100" IndentRight="CloseBox.WIDTH+2" Component="MainTitleBar"/>
<Tile Name="CloseBox" JustX="RIGHT" X="4" Component="CloseBox"/></Tile>"#,
    );
    assert_eq!(kids[0].x, NodeSpan::Stretch { start: 0, end: 20 });
}

/// StealthX's `WndMax` `JustX="RIGHT" X="WndClose.LEFT-3"`: the sibling's
/// edge is a point, and the tile's far edge sits on it.
#[test]
fn a_right_justified_tile_ends_on_a_siblings_edge() {
    let kids = root_of(
        br#"<Tile Name="W" Component="MainWindow">
<Tile Name="CloseBox" JustX="RIGHT" X="4" Component="CloseBox"/>
<Tile Name="XfireLogo" JustX="RIGHT" X="CloseBox.LEFT-3" Component="XfireLogo"/></Tile>"#,
    );
    let at = NodeSpan::Fixed {
        at: Anchor::End(25),
        size: 40,
    };
    assert_eq!(kids[1].x, at);
}

/// Combat's `JoinPlayTab` `X="CenterConsole.RIGHT"`: an edge of a centred
/// sibling places the tile from the centre too (at 200 px: 111 both ways).
#[test]
fn a_tile_beside_a_centred_sibling_is_centred() {
    let kids = root_of(
        br#"<Tile Name="W" Component="MainWindow">
<Tile Name="CloseBox" JustX="CENTER" X="0" Component="CloseBox"/>
<Tile Name="XfireLogo" X="CloseBox.RIGHT+2" Component="XfireLogo"/></Tile>"#,
    );
    let at = NodeSpan::Fixed {
        at: Anchor::centre(31),
        size: 40,
    };
    assert_eq!(kids[1].x, at);
}

/// Total Chaos's `AdArea` `Y="MainTitleBar.BOTTOM"` inside `AdBar`, itself
/// at `MainTitleBar.BOTTOM`: a name of the parent's siblings, in the
/// child's frame.
#[test]
fn a_child_sees_its_parents_siblings_in_its_own_frame() {
    let kids = root_of(
        br#"<Tile Name="W" Component="MainWindow">
<Tile Name="MainTitleBar" ResizeX="100" Component="MainTitleBar"/>
<Tile Name="AdBar" Y="MainTitleBar.BOTTOM" ResizeX="100" Component="AdBar">
<Tile Name="AdArea" Y="MainTitleBar.BOTTOM" JustX="CENTER" Component="AdArea"/></Tile></Tile>"#,
    );
    assert_eq!(kids[1].y, fixed(50, 0));
    assert_eq!(kids[1].children[0].y, fixed(0, 0));
    assert_eq!(kids[1].children[0].role, NodeRole::Part);
}

/// Space Cowboy's `ChatEdit` `Y="ChatArea.BOTTOM+2"` under `ListViewBG2`
/// (`chatwindow.xml:34-37`): `ChatArea` is not its sibling but was laid
/// in the window before it, and `ListViewBG2` (on `ChatArea.BOTTOM+5`) is
/// fixed from the window's bottom, so `ChatArea`'s bottom (132 px up) is a
/// point in its frame: 67 px up from its own bottom (65 px up), less 2.
/// Its top is not (82 px from the window's top), so a `.TOP` reference
/// is refused there.
#[test]
fn a_child_sees_a_tile_laid_outside_its_parent_by_its_known_edges() {
    let pack = |edge: &str| {
        format!(
            r#"<Tile Name="W" Component="MainWindow">
<Tile Name="ChatArea" X="27" Y="82" IndentRight="31" IndentBottom="132" ResizeX="100" ResizeY="100" Component="MainTitleBar"/>
<Tile Name="ListViewBG2" X="26" Y="ChatArea.BOTTOM+5" IndentRight="92" IndentBottom="65" ResizeX="100" ResizeY="100" Component="AdBar">
<Tile Name="ChatEdit" X="1" IndentRight="1" Y="ChatArea.{edge}+2" IndentBottom="1" ResizeX="100" ResizeY="100" Component="AdArea"/></Tile></Tile>"#
        )
    };
    let kids = root_of(pack("BOTTOM").as_bytes());
    let fixed_end = |end: i16, size: u16| NodeSpan::Fixed {
        at: Anchor::End(end),
        size,
    };
    assert_eq!(kids[1].y, fixed_end(65, 62));
    assert_eq!(kids[1].children[0].y, fixed_end(1, 64));
    let e = imported(pack("TOP").as_bytes()).unwrap_err();
    assert!(
        e.to_string().contains("no tile ChatArea placed before it"),
        "{e}"
    );
}

/// xSLIMFIRE's tabs stretch (`ResizeX="100"`) up to their component's
/// `MaxWidth="65"`, each 12 px after the last.
#[test]
fn a_stretch_is_capped_by_its_components_max_width() {
    let parts = br#"<Components>
<Component Name="TabNormalButton" Class="PushButton" MaxWidth="65" MaxHeight="19"/>
<Component Name="TabServerButton" Class="PushButton" MaxWidth="65" MaxHeight="19"/>
</Components>"#;
    let xml = br#"<Tile Name="TabHeader" X="23" ResizeX="100" IndentRight="23" Component="TabHeader">
<Tile Name="TabNormalButton" ResizeX="100" ResizeY="100" Component="TabNormalButton"/>
<Tile Name="TabServerButton" X="TabNormalButton.RIGHT+12" Y="1" ResizeX="100" ResizeY="100" Component="TabServerButton"/>
</Tile>"#;
    let tree = imported_with(xml, parts).unwrap().1;
    let [normal, server] = &tree.root[..] else {
        panic!("{:?}", tree.root)
    };
    assert_eq!(normal.role, NodeRole::Tab(ViewKey::Friends));
    assert_eq!(
        (normal.x.clone(), normal.y.clone()),
        (fixed(0, 65), fixed(0, 19))
    );
    assert_eq!(
        (server.x.clone(), server.y.clone()),
        (fixed(77, 65), fixed(1, 19))
    );
}

/// Simple X's `AdArea` (`SimpleX.ini:121-127`, `[AdArea]` `MaxWidth=240`):
/// a centred stretch under its component's cap is centred over the span it
/// would stretch across, never pinned to that span's start: its frame is
/// that span (lead decision 32), from −7 to 7 before the end, so it lies at
/// ⌊(len − 240) / 2⌋ − 7 at every width.
#[test]
fn a_centred_capped_stretch_is_centred_in_its_span() {
    let parts =
        br#"<Components><Component Name="AdArea" Class="Tile" MaxWidth="240"/></Components>"#;
    let xml = br#"<Tile Name="MainWindow" ResizeX="100" ResizeY="100">
<Tile Name="AdArea" JustX="CENTER" Y="29" ResizeX="100" OutdentLeft="7" IndentRight="7" Component="AdArea"/>
</Tile>"#;
    let tree = imported_with(xml, parts).unwrap().1;
    let [ad] = &tree.root[..] else {
        panic!("{:?}", tree.root)
    };
    let want = NodeSpan::Fixed {
        at: Anchor::Centre {
            by: 0,
            before: 7,
            after: -7,
        },
        size: 240,
    };
    assert_eq!(ad.x, want);
    for len in [348, 349] {
        assert_eq!(ad.x.place(len).0, (len - 240).div_euclid(2) - 7, "{len}");
    }
}

/// A `Title` names the user only as text: Combat's `[Title]` is
/// `Class=Text` (`combat.ini:541-544`), Total Chaos's is the "T.C" plaque,
/// `Class="Tile"` art (`components.xml:451-460`).
#[test]
fn a_title_is_the_name_field_only_as_text() {
    let facts = |class, has_art| Facts {
        has_art,
        class: Some(class),
        children: &[],
    };
    let text = role("Title", Some("Title"), None, &facts("Text", false));
    assert_eq!(text, Some(Role::Shows(NodeRole::NameField)));
    let plaque = role("Title", Some("Title"), None, &facts("Tile", true));
    assert_eq!(plaque, Some(Role::Shows(NodeRole::Decor)));
}

/// SimpleX's `[TabAddButton]` `Class=TabControl` holds `AddButton`,
/// `AddServerButton` and `SearchFiles`: one slot of the button row, a
/// group of buttons; Combat's knob control is the tab strip.
#[test]
fn an_ini_tab_control_slot_is_a_group_of_buttons() {
    let kids = ["AddButton".to_owned(), "SearchFiles".to_owned()];
    let facts = Facts {
        has_art: false,
        class: Some("TabControl"),
        children: &kids,
    };
    let slot = role(
        "TabAddButton",
        Some("TabAddButton"),
        Some(&Role::Shows(NodeRole::Group)),
        &facts,
    );
    assert_eq!(slot, Some(Role::Shows(NodeRole::Group)));
    let plain = Facts {
        has_art: true,
        class: Some("PushButton"),
        children: &[],
    };
    let search = role("SearchFiles", Some("SearchFiles"), slot.as_ref(), &plain);
    assert_eq!(
        search,
        Some(Role::Acts(
            NodeRole::Button,
            Some(NodeTrigger {
                on: SkinEvent::Click,
                run: SkinAction::SearchFor,
            })
        ))
    );
    let knobs = ["Knob01".to_owned(), "Knob04".to_owned()];
    let strip = Facts {
        has_art: false,
        class: Some("TabControl"),
        children: &knobs,
    };
    let tc = role(
        "TabControl",
        Some("TabControl"),
        Some(&Role::Shows(NodeRole::Group)),
        &strip,
    );
    assert_eq!(tc, Some(Role::Shows(NodeRole::TabStrip)));
    let fourth = role("Knob04", Some("Knob04"), tc.as_ref(), &plain);
    assert_eq!(fourth, Some(Role::Shows(NodeRole::Knob(ViewKey::Servers))));
}

/// StealthX's rail `InfoJoinChatTab` (`Component="ChatTab"`,
/// `Class="TabControl"`) holds one button per chat state (`popups.xml:75-81`):
/// a button bar of pages, not a per-view slot (its name reads "info"/"chat").
#[test]
fn a_tab_control_of_chat_state_buttons_is_a_button_bar() {
    let kids = [
        "HostChatButton".to_owned(),
        "JoinChatButton".to_owned(),
        "LeaveChatButton".to_owned(),
    ];
    let facts = Facts {
        has_art: false,
        class: Some("TabControl"),
        children: &kids,
    };
    let bar = role(
        "InfoJoinChatTab",
        Some("ChatTab"),
        Some(&Role::Shows(NodeRole::Decor)),
        &facts,
    );
    assert_eq!(bar, Some(Role::Shows(NodeRole::ButtonBar)));
}

/// Spec A6 row 6: Classic's `MainTitleBar` `MinHeight="51"` over 47 px art
/// (`xfirecomponents.xml:65-69`) is 51 tall, so `GripperTopLeft`
/// `Y="MainTitleBar.Bottom-15"` lands at y 36, not 32.
#[test]
fn a_components_min_size_raises_a_fixed_tile_above_its_art() {
    let parts = br#"<Components>
<Component Name="MainTitleBar" MinHeight="51"><Images State="Normal"><Image Type="Middle">bar-300x47</Image></Images></Component>
<Component Name="XfireLogo"><Images State="Normal"><Image Type="Middle">logo-25x44</Image></Images></Component>
</Components>"#;
    let xml = br#"<Tile Name="W" Component="MainWindow">
<Tile Name="MainTitleBar" ResizeX="100" Component="MainTitleBar"/>
<Tile Name="XfireLogo" Y="MainTitleBar.Bottom-15" Component="XfireLogo"/></Tile>"#;
    let root = imported_with(xml, parts).unwrap().1.root;
    assert_eq!(root[0].y, fixed(0, 51));
    assert_eq!(root[1].y, fixed(36, 44));
}

/// Spec A9 row 9: a component's `DrawOnTopmost` (any case, Classic's
/// `TheX`, `xfirecomponents.xml:147`) lifts its tile above every sibling's
/// `Z`; `DrawOnBottommost` drops it below them.
#[test]
fn draw_on_topmost_lifts_a_tile_out_of_its_siblings_order() {
    let parts = br#"<Components>
<Component Name="XfireLogo" DrawOnTopMost="True"><Images State="Normal"><Image Type="Middle">logo-40x30</Image></Images></Component>
<Component Name="CloseBox" DrawOnBottommost="true"><Images State="Normal"><Image Type="Middle">close-18x16</Image></Images></Component>
<Component Name="MainTitleBar"><Images State="Normal"><Image Type="Middle">bar-300x50</Image></Images></Component>
</Components>"#;
    let xml = br#"<Tile Name="W" Component="MainWindow">
<Tile Name="XfireLogo" Z="2" Component="XfireLogo"/>
<Tile Name="MainTitleBar" Z="100" Component="MainTitleBar"/>
<Tile Name="CloseBox" Component="CloseBox"/></Tile>"#;
    let root = imported_with(xml, parts).unwrap().1.root;
    let z: Vec<i16> = root.iter().map(|n| n.z).collect();
    assert_eq!(z, vec![1002, 100, -1000]);
}

/// Plan SKW3 (lead ruling b): xfire-classic's chat `ChatEdit`
/// (`xfirechatwindow.xml:211-238`: `Y=Divider.BOTTOM ResizeY=100
/// IndentBottom=19`, after `ChatArea` `ResizeY=80` and a 14 px divider)
/// stretches past the moving divider and keeps its 19 px end inset, where
/// the importer once refused it.
#[test]
fn a_stretch_chained_past_a_moving_edge_keeps_its_end_inset() {
    let span = super::anchor_share::chained(
        ("Divider".to_owned(), 0),
        0,
        Some(100),
        (0, 19, None),
        (false, false),
        &super::anchor::Y,
    )
    .unwrap();
    assert_eq!(
        span,
        NodeSpan::Share {
            at: Anchor::After {
                sibling: "Divider".into(),
                gap: 0,
            },
            permille: 1000,
            end: 19,
        }
    );
}

#[test]
fn imported_view_titles_follow_their_text_binding_and_own_events() {
    let tiles = br#"<Tile Name="MainWindow">
<Tile Name="FriendsCaption" Component="FriendsCaption"/>
<Tile Name="ServerCaption" Component="ServerCaption" X="60"/>
</Tile>"#;
    let components = br#"<Components>
<Component Name="FriendsCaption" Class="Text" Events="Transparent" MinWidth="40" MinHeight="15">
    <Text>FriendsTitle</Text>
</Component>
<Component Name="ServerCaption" Class="Text" MinWidth="40" MinHeight="15">
    <Text>ServerTitle</Text>
    <Triggers><Trigger Type="OnClick">ShowServers</Trigger></Triggers>
</Component>
</Components>"#;
    let (_, tree) = imported_with(tiles, components).unwrap();
    assert_eq!(tree.root[0].role, NodeRole::ViewTitle(ViewKey::Friends));
    assert_eq!(
        tree.root[0].triggers,
        Vec::<rekindle_types::dto::skin_action::NodeTrigger>::new()
    );
    assert_eq!(tree.root[1].role, NodeRole::Tab(ViewKey::Servers));
    assert_eq!(
        tree.root[1].triggers,
        [NodeTrigger {
            on: SkinEvent::Click,
            run: SkinAction::ShowView(EngineView::Servers)
        }]
    );
}
