//! Place status-menu declarations alongside an imported status field that
//! had no layout tile of its own (SKW3). Both XML and INI feed this pass.

use std::collections::{BTreeMap, BTreeSet};

use rekindle_types::dto::skin::SkinWindow;
use rekindle_types::dto::skin_action::SkinEvent;
use rekindle_types::dto::skin_tree::{Anchor, NodeRole, NodeSpan, SkinNode, SkinTree};

use crate::skin_tree::import::{bad, Files, Walk};
use crate::skin_tree::triggers::{event_of, own_triggers, Groups};
use crate::skin_tree::Sibs;

use super::tree::Node;
use super::xfire_xml::{descendants, title::Decode};
use super::ImportError;

fn is_status_menu(component: &Node) -> bool {
    own_triggers(component).any(|trigger| {
        trigger.text.eq_ignore_ascii_case("MenuStatus")
            && matches!(
                trigger.attr_ci("Type").and_then(|s| event_of(s.trim())),
                Some(SkinEvent::Click | SkinEvent::LeftDown)
            )
    })
}

fn declared(components: &[Node]) -> impl Iterator<Item = &Node> {
    components
        .iter()
        .flat_map(|root| descendants(root, "Component"))
        .filter(|component| is_status_menu(component))
}

fn lays(root: &Node, name: &str) -> bool {
    (root.name.eq_ignore_ascii_case("Tile")
        && root
            .attr_ci("Component")
            .or_else(|| root.attr_ci("Name"))
            .is_some_and(|id| id.trim().eq_ignore_ascii_case(name)))
        || root.children.iter().any(|child| lays(child, name))
}

pub(crate) fn omitted<'a>(layout: &Node, components: &'a [Node]) -> Vec<&'a Node> {
    let mut seen = BTreeSet::new();
    declared(components)
        .filter(|component| {
            component.attr_ci("Name").is_some_and(|name| {
                seen.insert(name.trim().to_ascii_lowercase())
                    && !lays(layout, name.trim())
                    && !components.iter().any(|root| {
                        root.name.eq_ignore_ascii_case("Popups") && lays(root, name.trim())
                    })
            })
        })
        .collect()
}

fn field_row(nodes: &mut Vec<SkinNode>) -> Option<(&mut Vec<SkinNode>, usize)> {
    if let Some(index) = nodes
        .iter()
        .position(|node| node.role == NodeRole::StatusText)
    {
        return Some((nodes, index));
    }
    nodes
        .iter_mut()
        .find_map(|node| field_row(&mut node.children))
}

/// The stock Standard declaration that Total Chaos carries places its
/// DownArrow at StatusEdit.TOP and StatusEdit.RIGHT + 5 (standard.ini,
/// lines 512–522). Reserve each button's imported width plus that gap
/// inside the existing status row, leaving its outer edges and views
/// anchor where the synthesized field initially laid them.
fn place(tree: &mut SkinTree, mut controls: Vec<SkinNode>) -> Result<(), ImportError> {
    if controls.is_empty() {
        return Ok(());
    }
    let (row, index) = field_row(&mut tree.root)
        .ok_or_else(|| bad("status controls need their synthesized status field"))?;
    let field = &mut row[index];
    let (
        NodeSpan::Stretch { end, .. },
        NodeSpan::Fixed {
            at: Anchor::Start(top),
            ..
        },
    ) = (&mut field.x, &field.y)
    else {
        return Err(bad(
            "the synthesized status row needs a stretched width and a fixed top",
        ));
    };
    for control in controls.iter_mut().rev() {
        let (NodeSpan::Fixed { size: width, .. }, NodeSpan::Fixed { size: height, .. }) =
            (&control.x, &control.y)
        else {
            return Err(bad(format!(
                "{}: status control needs a fixed size",
                control.id
            )));
        };
        let width = *width;
        control.x = NodeSpan::Fixed {
            at: Anchor::End(*end),
            size: width,
        };
        *end = (i32::from(*end) + i32::from(width) + 5)
            .try_into()
            .map_err(|_| bad("the status control row is too wide"))?;
        control.y = NodeSpan::Fixed {
            at: Anchor::Start(*top),
            size: *height,
        };
        control.z = control.z.saturating_add(field.z);
        control.role = NodeRole::StatusList;
    }
    let after_field = index + 1;
    row.splice(after_field..after_field, controls);
    Ok(())
}

pub(crate) fn restore(
    tree: &mut SkinTree,
    missing: &[&Node],
    piece: Decode<'_>,
) -> Result<Files, ImportError> {
    if missing.is_empty() {
        return Ok(Files::new());
    }
    let mut by_name = BTreeMap::new();
    let mut expected = Vec::new();
    let mut tiles = Vec::new();
    for component in missing {
        let name = component
            .attr_ci("Name")
            .ok_or_else(|| bad("unnamed status control"))?
            .trim();
        expected.push(name.to_owned());
        by_name.insert(name.to_ascii_lowercase(), *component);
        tiles.push(Node {
            name: "Tile".to_owned(),
            attrs: BTreeMap::from([("Component".to_owned(), name.to_owned())]),
            ..Node::default()
        });
    }
    // A synthesized control must retain every declared image. The ordinary
    // walk permits undefined legacy art on authored tiles.
    let strict = |name: &str, colour: Option<&str>| {
        piece(name, colour).map_err(|error| bad(format!("status control art {name}: {error}")))
    };
    let mut walk = Walk {
        window: SkinWindow::Main,
        group_ids: Groups::of(&by_name),
        by_name,
        piece: &strict,
        files: Files::new(),
        images: BTreeMap::new(),
        groups: Vec::new(),
        popups: BTreeSet::new(),
        prefix: String::new(),
    };
    let layout = Node {
        children: tiles,
        ..Node::default()
    };
    let controls = walk.walk(&layout, None, &Sibs::default(), &[])?;
    for (component, control) in missing.iter().zip(&controls) {
        if control.art.is_none() && component.children_named("Images").next().is_some() {
            return Err(bad(format!(
                "{}: status control needs its normal art",
                control.id
            )));
        }
    }
    place(tree, controls)?;
    tree.restored_status_controls = expected;

    Ok(walk.files)
}
