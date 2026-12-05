//! Normalize legacy Xfire stacking wherever a frame strip would take a
//! control's press. Plain decoration already passes pointer events through,
//! and drag areas with holes keep their authored paint order.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use rekindle_types::dto::skin::SkinManifest;
use rekindle_types::dto::skin_action::SkinAction;
use rekindle_types::dto::skin_tree::{NodeRole, SkinNode, SkinTree};

use crate::skin_tree::target::{self, grip::sys_strip, Grip};
use crate::skin_tree::text_top::subtree;
use crate::skin_tree::validate::{stack_z, Apart};
use crate::skin_tree::{content, popup};

use super::ImportError;

pub(crate) fn strip(n: &SkinNode) -> bool {
    n.triggers.iter().any(|t| t.on.pointer())
        && n.triggers.iter().all(|t| !t.presses() || t.frame_gesture())
        && (matches!(n.role, NodeRole::Drag | NodeRole::TitleBar)
            || n.triggers.iter().any(|t| t.run == SkinAction::DragWindow)
            || sys_strip(n))
}

pub(crate) fn control(n: &SkinNode) -> bool {
    !n.frame_node() && !strip(n) && (n.interactive() || n.triggers.iter().any(|t| t.on.pointer()))
}

type Rect = [i32; 4];

fn intersection_area(a: Rect, b: Rect) -> i64 {
    let length = |axis: usize| {
        i64::from(
            ((a[axis] + a[axis + 2]).min(b[axis] + b[axis + 2]) - a[axis].max(b[axis])).max(0),
        )
    };
    length(0) * length(1)
}

pub(crate) fn blocks(area: Rect, rect: Rect, grip: Option<&Grip>) -> bool {
    match grip {
        Some(grip) => {
            // The Host's grip holes are disjoint and already clipped to the band.
            let passed: i64 = grip
                .holes
                .iter()
                .map(|hole| intersection_area(area, *hole))
                .sum();
            intersection_area(area, grip.laid.area) > passed
        }
        None => intersection_area(area, rect) > 0,
    }
}

struct Sample<'a> {
    boxes: BTreeMap<&'a str, Rect>,
    targets: Vec<target::Laid>,
    grips: Vec<Grip>,
}

impl<'a> Sample<'a> {
    fn new(tree: &'a SkinTree, at: (i32, i32)) -> Self {
        let boxes = tree
            .boxes(at.0, at.1)
            .into_iter()
            .map(|(node, rect)| (node.id.as_str(), rect))
            .collect();
        let targets = target::targets(tree, at);
        let grips = target::grips(tree, at, &targets);
        Self {
            boxes,
            targets,
            grips,
        }
    }

    fn blocks(&self, control: &SkinNode, strip: &SkinNode) -> bool {
        let area = self
            .targets
            .iter()
            .find(|t| t.id == control.id)
            .map_or(self.boxes[control.id.as_str()], |t| t.area);
        let rect = self.boxes[strip.id.as_str()];
        let grip = self.grips.iter().find(|g| g.laid.id == strip.id);
        blocks(area, rect, grip)
    }
}

fn raise_controls(
    nodes: &mut [SkinNode],
    placed: &[SkinNode],
    samples: &[Sample<'_>],
    apart: &Apart<'_>,
    scope: &str,
    changes: &mut Vec<String>,
) -> Result<(), ImportError> {
    let branches: Vec<_> = placed.iter().map(subtree).collect();
    let mut order: Vec<_> = (0..nodes.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse((stack_z(&placed[i]), i)));
    for (position, &i) in order.iter().enumerate() {
        let controls: Vec<_> = branches[i].iter().copied().filter(|n| control(n)).collect();
        // A descendant cannot escape its parent's stacking context. Lift
        // the control's branch at the first level where the paths differ.
        let blocker = order[..position]
            .iter()
            .filter_map(|&j| {
                branches[j]
                    .iter()
                    .copied()
                    .filter(|n| strip(n))
                    .find(|strip| {
                        controls.iter().any(|control| {
                            !apart.apart(&control.id, &strip.id)
                                && samples.iter().any(|sample| sample.blocks(control, strip))
                        })
                    })
                    .map(|strip| (nodes[j].z, &strip.id))
            })
            .max_by_key(|(z, _)| *z);
        if let Some((top, strip)) = blocker {
            let node = &mut nodes[i];
            let z = top.checked_add(1).ok_or_else(|| ImportError::Format {
                file: "skin tree".to_owned(),
                detail: format!("{}: no Z above {strip}", node.id),
            })?;
            changes.push(format!(
                "{scope} {}: Z {} -> {z} (above {strip})",
                node.id, node.z
            ));
            node.z = z;
        }
    }
    for (node, placed) in nodes.iter_mut().zip(placed) {
        raise_controls(
            &mut node.children,
            &placed.children,
            samples,
            apart,
            scope,
            changes,
        )?;
    }
    Ok(())
}

fn protect(
    tree: &mut SkinTree,
    placed: &SkinTree,
    sizes: [(i32, i32); 2],
    scope: &str,
    changes: &mut Vec<String>,
) -> Result<(), ImportError> {
    let samples = sizes.map(|size| Sample::new(placed, size));
    raise_controls(
        &mut tree.root,
        &placed.root,
        &samples,
        &Apart::new(&placed.root),
        scope,
        changes,
    )
}

pub(super) fn normalize(manifest: &mut SkinManifest) -> Result<String, ImportError> {
    let mut changes = Vec::new();
    for (window, layout) in &mut manifest.windows {
        // Measure content-sized titles with the Host's own words and
        // leave the package's symbolic anchors intact.
        let mut placed = layout.clone();
        content::serve(&mut placed);
        // Compare the served minimum and a large window, where stretched
        // and end-anchored boxes can meet.
        let sizes = [target::window(layout), (1200, 900)];
        if let (Some(tree), Some(placed)) = (&mut layout.tree, &placed.tree) {
            protect(tree, placed, sizes, &format!("{window:?}"), &mut changes)?;
        }
        for (name, popup) in &mut layout.popups {
            let sizes =
                [layout.min_height, 900].map(|height| target::window(&popup::frame(popup, height)));
            protect(
                &mut popup.tree,
                &placed.popups[name].tree,
                sizes,
                &format!("{window:?} popup {name}"),
                &mut changes,
            )?;
        }
    }
    let mut notice = String::new();
    if !changes.is_empty() {
        let _ = writeln!(notice, "\nLayout changes ({} made)", changes.len());
        for change in changes {
            let _ = writeln!(notice, "  {change}");
        }
    }
    Ok(notice)
}
