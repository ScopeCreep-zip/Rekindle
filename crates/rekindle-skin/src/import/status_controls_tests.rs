use std::path::Path;

use rekindle_types::dto::skin::{RegionState, SkinWindow};
use rekindle_types::dto::skin_action::{EngineMenu, NodeTrigger, SkinAction, SkinEvent};
use rekindle_types::dto::skin_tree::{Anchor, NodeRole, NodeSpan, ShellNode, SkinTree};

use crate::{builtin, manifest, package, serve, skin_tree, validate};

use super::{xfire_xml, Tree};

fn walk(root: &Path) -> impl Iterator<Item = std::path::PathBuf> {
    let mut dirs = vec![root.to_path_buf()];
    let mut files = Vec::new();
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                if path.file_name().unwrap() != "installer" {
                    dirs.push(path);
                }
            } else {
                files.push(path);
            }
        }
    }
    files.into_iter()
}

fn source(id: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../legacy/skins")
        .join(id)
}

fn status_nodes(nodes: &[ShellNode]) -> Vec<&ShellNode> {
    nodes
        .iter()
        .flat_map(|node| {
            std::iter::once(node)
                .filter(|node| node.role == NodeRole::StatusList)
                .chain(status_nodes(&node.children))
        })
        .collect()
}

fn opens_status(node: &ShellNode) -> bool {
    node.triggers
        .iter()
        .any(|t| t.presses() && t.run == SkinAction::Menu(EngineMenu::Status))
}

#[test]
fn every_builtin_declaration_for_a_status_menu_has_a_served_control() {
    for pack in builtin::PACKS {
        let declared = walk(&source(pack.id))
            .filter(|path| {
                path.extension().is_some_and(|ext| {
                    ext.eq_ignore_ascii_case("xml") || ext.eq_ignore_ascii_case("ini")
                })
            })
            .map(|path| {
                let bytes = std::fs::read(path).unwrap();
                let source: String = String::from_utf8_lossy(&bytes)
                    .to_ascii_lowercase()
                    .chars()
                    .filter(|c| !c.is_whitespace() && !matches!(c, '\0' | '"'))
                    .collect();
                [
                    "action.lbtndown=menustatus",
                    "action.click=menustatus",
                    "<triggertype=onleftbuttondown>menustatus</trigger>",
                    "<triggertype=onclick>menustatus</trigger>",
                ]
                .iter()
                .map(|pattern| source.matches(pattern).count())
                .sum::<usize>()
            })
            .sum::<usize>();
        if pack.id == "total-chaos" {
            assert_eq!(declared, 1, "Total Chaos's source declaration");
        }
        let sheet = serve::stylesheet(pack.bytes, &blake3::hash(pack.bytes).to_string()).unwrap();
        let laid: Vec<_> = sheet
            .shells
            .iter()
            .filter(|shell| shell.window == SkinWindow::Main)
            .flat_map(|shell| status_nodes(&shell.root))
            .collect();
        assert_eq!(laid.len(), declared, "{}", pack.id);
        assert!(laid.iter().all(|node| opens_status(node)), "{}", pack.id);
    }
}

fn arrow_bounds(tree: &SkinTree, w: i32, h: i32) -> [i32; 4] {
    let boxes = tree.boxes(w, h);
    let find = |id| boxes.iter().find(|(node, _)| node.id == id).unwrap().1;
    let field = find("StatusEdit");
    let arrow = find("DownArrow");
    let views = find("TabbedControl");
    assert_eq!(arrow[0], field[0] + field[2] + 5);
    assert_eq!(arrow[1], field[1]);
    assert_eq!(arrow[0] + arrow[2], views[0] + views[2]);
    assert_eq!(views[1], field[1] + field[3]);
    assert_eq!(arrow[2..], [18, 18]);
    arrow
}

#[test]
fn total_chaos_serves_the_status_arrow_press_and_both_original_states() {
    let (_, pack) = builtin::find("builtin:total-chaos").unwrap();
    let canonical = validate::run(pack.bytes).unwrap();
    let address = canonical.address();
    let sheet = serve::stylesheet(&canonical.bytes, &address).unwrap();
    let shell = sheet
        .shells
        .iter()
        .find(|s| s.window == SkinWindow::Main && s.popup.is_none())
        .unwrap();
    let nodes = status_nodes(&shell.root);
    let [arrow] = nodes.as_slice() else {
        panic!("expected one status list control, got {nodes:?}")
    };
    assert_eq!(arrow.id, "DownArrow");
    assert_eq!(
        arrow.triggers,
        [NodeTrigger {
            on: SkinEvent::LeftDown,
            run: SkinAction::Menu(EngineMenu::Status)
        }]
    );
    assert!(arrow.menu_names.contains_key(&EngineMenu::Status));
    let flow = shell
        .reflow
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .find(|node| node.id == arrow.id)
        .unwrap();
    let art = flow.art.as_ref().unwrap();
    let originals = super::winamp::archive::unpack_selected(
        include_bytes!("../../../../legacy/skins-src/standard.zip"),
        &["statusarrow.gif", "statusarrow_down.gif"],
    )
    .unwrap()
    .0;
    for (name, piece) in [
        ("statusarrow.gif", &art.normal),
        ("statusarrow_down.gif", &art.states[&RegionState::Down]),
    ] {
        let (_, path) = piece
            .image
            .strip_prefix(serve::origin())
            .and_then(serve::parse_path)
            .unwrap();
        let png = serve::body(&canonical.bytes, &address, path)
            .unwrap()
            .unwrap();
        assert_eq!(
            xfire_xml::bitmap::decode(&piece.image, &png.bytes).unwrap(),
            xfire_xml::bitmap::decode(name, &originals[name]).unwrap()
        );
        assert!(sheet.css.contains(&piece.image));
    }
    let package = package::read(pack.bytes).unwrap();
    let layout = &manifest::served(&package).unwrap().windows[&SkinWindow::Main];
    let tree = layout.tree.as_ref().unwrap();
    let first = arrow_bounds(tree, 470, 555);
    let wider = arrow_bounds(tree, 601, 555);
    assert_eq!(wider[0] - first[0], 131);
}

#[test]
fn total_chaos_source_import_requires_its_declared_status_arrow() {
    let root = source("total-chaos").join("Total_Chaos");
    let source: Tree = walk(&root)
        .map(|path| {
            (
                path.strip_prefix(&root)
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .to_owned(),
                std::fs::read(&path).unwrap(),
            )
        })
        .collect();
    let read = xfire_xml::read(&source).unwrap();
    let tree = read.windows[&SkinWindow::Main].0.tree.as_ref().unwrap();
    arrow_bounds(tree, 470, 555);
    assert_eq!(tree.restored_status_controls, ["DownArrow"]);

    let mut persisted: SkinTree =
        serde_json::from_slice(&serde_json::to_vec(tree).unwrap()).unwrap();
    skin_tree::validate::check_status_controls("main", &persisted).unwrap();
    let content = persisted
        .root
        .iter_mut()
        .find(|node| node.id == "Content")
        .unwrap();
    content.children.retain(|node| node.id != "DownArrow");
    let error = skin_tree::validate::check_status_controls("main", &persisted).unwrap_err();
    assert!(error.to_string().contains("DownArrow"), "{error}");
}

#[test]
fn status_row_restores_each_omitted_primary_status_menu_declaration() {
    let components = [super::tree::parse(
        "components.xml",
        br#"<Components>
            <Component Name="Narrow" Class="Menu" MinWidth="11" MinHeight="10">
                <Trigger Type="OnClick">MenuStatus</Trigger>
            </Component>
            <Component Name="Wide" Class="Menu" MinWidth="17" MinHeight="19">
                <Trigger Type="OnLeftButtonDown">MenuStatus</Trigger>
            </Component>
            <Component Name="AlreadyPlaced" Class="Menu">
                <Trigger Type="OnLeftButtonDown">MenuStatus</Trigger>
            </Component>
            <Component Name="ContextOnly" Class="Menu">
                <Trigger Type="OnRightButtonDown">MenuStatus</Trigger>
            </Component>
        </Components>"#,
    )
    .unwrap()];
    let layout = super::tree::parse(
        "main.xml",
        br#"<Tile><Tile Name="OtherAlias" Component="AlreadyPlaced"/></Tile>"#,
    )
    .unwrap();
    let missing = super::status_controls::omitted(&layout, &components);
    let (_, pack) = builtin::find("builtin:total-chaos").unwrap();
    let mut windows = manifest::parse(&package::read(pack.bytes).unwrap())
        .unwrap()
        .windows;
    let mut tree = windows.remove(&SkinWindow::Main).unwrap().tree.unwrap();
    // A freshly imported pack already has its real status control placed.
    let row = &mut tree
        .root
        .iter_mut()
        .find(|n| n.id == "Content")
        .unwrap()
        .children;
    if let Some(index) = row.iter().position(|n| n.id == "DownArrow") {
        let NodeSpan::Fixed {
            at: Anchor::End(original_end),
            ..
        } = row.remove(index).x
        else {
            panic!("expected an end-anchored status control");
        };
        let field = row.iter_mut().find(|n| n.id == "StatusEdit").unwrap();
        let NodeSpan::Stretch { end, .. } = &mut field.x else {
            panic!("expected a stretched status field");
        };
        *end = original_end;
        tree.restored_status_controls.clear();
    }
    super::status_controls::restore(&mut tree, &missing, &|file, _| {
        panic!("unexpected art {file}")
    })
    .unwrap();
    assert_eq!(tree.restored_status_controls, ["Narrow", "Wide"]);
    skin_tree::validate::check_status_controls("main", &tree).unwrap();
    let boxes = tree.boxes(470, 555);
    let find = |id| boxes.iter().find(|(node, _)| node.id == id).unwrap().1;
    let field = find("StatusEdit");
    let narrow = find("Narrow");
    let wide = find("Wide");
    assert_eq!(narrow, [field[0] + field[2] + 5, field[1], 11, 10]);
    assert_eq!(wide, [narrow[0] + narrow[2] + 5, field[1], 17, 19]);
    assert_eq!(
        wide[0] + wide[2],
        find("TabbedControl")[0] + find("TabbedControl")[2]
    );
}
