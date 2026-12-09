//! The Total Chaos DownArrow is the stock Standard component copied into
//! XML, with the same size, trigger, accelerator and exact bitmap names
//! (Standard's standard.ini:734–747). Its download omits the two files.
//! Bind that declaration to the original shared Xfire bitmaps explicitly.

use rekindle_types::dto::skin::{SkinError, SkinManifest, SkinRule, SkinWindow};
use rekindle_types::dto::skin_tree::{Anchor, NodeRole, NodeSpan, WindowButtonKind};

use crate::import::{status_controls, tree, winamp::archive, ImportError, Tree};
use crate::package::{Package, MANIFEST};
use crate::skin_tree::import::Files;
use crate::skin_tree::validate::HIT;

use super::{bitmap, file};

const COMPONENTS: &[u8] =
    include_bytes!("../../../../../legacy/skins/total-chaos/Total_Chaos/components.xml");
const LAYOUT: &[u8] =
    include_bytes!("../../../../../legacy/skins/total-chaos/Total_Chaos/mainwindow.xml");
const STANDARD: &[u8] = include_bytes!("../../../../../legacy/skins-src/standard.zip");
const ART: [&str; 2] = ["statusarrow.gif", "statusarrow_down.gif"];
const ID: &str = "total-chaos";

fn standard_art() -> Result<Tree, ImportError> {
    let (art, _) = archive::unpack_selected(STANDARD, &ART)?;
    for name in ART {
        file(&art, name)?;
    }
    Ok(art)
}

pub(super) fn shared_status_art(source: &Tree) -> Result<Tree, ImportError> {
    if file(source, "components.xml").is_ok_and(|bytes| bytes == COMPONENTS) {
        return standard_art();
    }
    Ok(Tree::new())
}

/// Project the same import onto the immutable, previously compiled
/// archive. The regular Host placement and validation passes then see
/// the new nodes and images as they would in a fresh import.
pub(crate) fn place(
    manifest: &mut SkinManifest,
    package: &Package<'_>,
) -> Result<Files, SkinError> {
    if !projects_layout(manifest, package)
        .ok_or_else(|| refuse("the registered Total Chaos archive"))?
    {
        return Ok(Files::new());
    }
    space_chat_caption(manifest);
    let tree = manifest
        .windows
        .get_mut(&SkinWindow::Main)
        .and_then(|window| window.tree.as_mut())
        .ok_or_else(|| refuse("the imported main tree"))?;
    if !tree.restored_status_controls.is_empty() {
        return Ok(Files::new());
    }
    let invalid = |error: ImportError| refuse(&error.to_string());
    let components = [tree::parse("components.xml", COMPONENTS).map_err(invalid)?];
    let layout = tree::parse("mainwindow.xml", LAYOUT).map_err(invalid)?;
    let art = standard_art().map_err(invalid)?;
    let decode = |name: &str, _: Option<&str>| bitmap::decode(name, file(&art, name)?);
    status_controls::restore(
        tree,
        &status_controls::omitted(&layout, &components),
        &decode,
    )
    .map_err(invalid)
}

/// The original seven-pixel buttons are eight pixels apart. Give their
/// existing faces room for disjoint hit targets, keeping Close anchored.
fn space_chat_caption(manifest: &mut SkinManifest) {
    let Some(title) = manifest
        .windows
        .get_mut(&SkinWindow::Chat)
        .and_then(|window| window.tree.as_mut())
        .and_then(|tree| {
            tree.root
                .iter_mut()
                .find(|node| node.id == "ChatMainTitleBar")
        })
    else {
        return;
    };
    let Some(close) = title
        .children
        .iter()
        .find_map(|node| match (&node.role, &node.x) {
            (
                NodeRole::WindowButton(WindowButtonKind::Close),
                NodeSpan::Fixed {
                    at: Anchor::End(offset),
                    ..
                },
            ) => Some(*offset),
            _ => None,
        })
    else {
        return;
    };
    let stride = i16::try_from(HIT).expect("caption target fits in i16");
    for node in &mut title.children {
        let steps = match node.role {
            NodeRole::WindowButton(WindowButtonKind::Maximize) => 1,
            NodeRole::WindowButton(WindowButtonKind::Minimize) => 2,
            _ => continue,
        };
        if let NodeSpan::Fixed {
            at: Anchor::End(offset),
            ..
        } = &mut node.x
        {
            *offset = close + steps * stride;
        }
    }
}

/// Whether the archive takes the built-in layout projection.
pub(crate) fn projects_layout(manifest: &SkinManifest, package: &Package<'_>) -> Option<bool> {
    if manifest.id != ID {
        return Some(false);
    }
    let (_, pack) = crate::builtin::find("builtin:total-chaos")?;
    Some(package.is_archive(pack.bytes))
}

fn refuse(expected: &str) -> SkinError {
    SkinError::new(
        MANIFEST,
        SkinRule::BadValue {
            field: "windows.main.tree.status".to_owned(),
            expected: expected.to_owned(),
        },
    )
}
