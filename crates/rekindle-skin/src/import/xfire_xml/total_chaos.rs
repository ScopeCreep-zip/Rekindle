//! The Total Chaos DownArrow is the stock Standard component copied into
//! XML, with the same size, trigger, accelerator and exact bitmap names
//! (Standard's standard.ini:734–747). Its download omits the two files.
//! Bind that declaration to the original shared Xfire bitmaps explicitly.

use rekindle_types::dto::skin::{SkinError, SkinManifest, SkinRule, SkinWindow};

use crate::import::{status_controls, tree, winamp::archive, ImportError, Tree};
use crate::package::{Package, MANIFEST};
use crate::skin_tree::import::Files;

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
    if !projects_status_art(manifest, package)
        .ok_or_else(|| refuse("the registered Total Chaos archive"))?
    {
        return Ok(Files::new());
    }
    let tree = manifest
        .windows
        .get_mut(&SkinWindow::Main)
        .and_then(|window| window.tree.as_mut())
        .ok_or_else(|| refuse("the imported main tree"))?;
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

/// Whether this package still needs the legacy archive projection.
pub(crate) fn projects_status_art(manifest: &SkinManifest, package: &Package<'_>) -> Option<bool> {
    if manifest.id != ID {
        return Some(false);
    }
    let (_, pack) = crate::builtin::find("builtin:total-chaos")?;
    let restored = manifest
        .windows
        .get(&SkinWindow::Main)
        .and_then(|window| window.tree.as_ref())
        .is_some_and(|tree| !tree.restored_status_controls.is_empty());
    Some(!restored && package.is_archive(pack.bytes))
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
