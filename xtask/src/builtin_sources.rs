//! The built-in skin packs' recorded sources (plan E7.7.3; owner rule
//! 2026-12-03: one standard format): each pack's id, legacy format, source
//! tree under `legacy/skins/` and the corrections our copy of that tree
//! makes. `cargo xtask import-builtins` writes every pack from here, and
//! `check-builtin-sources` (part of `cargo xtask check`) imports each again
//! and fails on any byte of its committed `.rkskin` or `.NOTICE` that the
//! importer no longer writes: the shipped packs once fell behind the
//! importer (PR #54's built-ins predated three of its importer changes),
//! and every check and fix then chased archives nothing generated.

use std::path::Path;

use anyhow::{bail, Context, Result};

use crate::import_skin::{imported, Format, Request, BUILTIN_DIR};

/// One built-in skin pack and the source it is imported from.
pub struct Source {
    pub id: &'static str,
    pub format: Format,
    /// The source tree, from the repository root (`legacy/skins/README.md`).
    pub from: &'static str,
    /// Each line our copy of the source changes from the author's, recorded
    /// in the NOTICE.
    pub corrections: &'static [&'static str],
    /// `(source URL, quote)`: Xfire's authorship stated outside the files
    /// (plan E7.7.3c).
    pub credit: Option<(&'static str, &'static str)>,
}

/// Every built-in skin pack, as `legacy/skins/README.md` lists them.
pub const SOURCES: &[Source] = &[
    xml("xfire-classic", "legacy/skins/xfire-classic/xfire"),
    Source {
        id: "symbiosis",
        format: Format::XfireXml,
        from: "legacy/skins/symbiosis/Symbiosis",
        corrections: &["Popups.xml:71 ChatInfoBackground IndentLeft: \"MainInfoLeftSide.Width\" -> \"ChatInfoLeftSide.Width\". The chat window's InfoView popup names the main window's popup's left side, a tile of another popup; its own ChatInfoLeftSide (Popups.xml:70) is the same InfoViewLeftSide component, the width the line means."],
        credit: None,
    },
    xml("onyx", "legacy/skins/onyx/Onyx"),
    Source {
        id: "xslimfire",
        format: Format::XfireXml,
        from: "legacy/skins/xslimfire/xSLIMFIRE",
        credit: None,
        corrections: &[
            "xSLIMFIREmainwindow.xml: the MenuBar stacks above the draggable MainTitleBar, and the badge in main/top-right.gif opens MenuFile from its left edge, clear of the caption buttons.",
            "xSLIMFIREpopups.xml:5 MainInfoViewPopup X: \"MainRightOuterEdge.RIGHT-15\" -> \"ResizeRight.RIGHT-15\". xSLIMFIRE's main window has no MainRightOuterEdge tile (Xfire's own loader refuses a missing anchor tile: \"XML Skin matching component (%ws) not found\"); its right outer edge tile is ResizeRight (xSLIMFIREmainwindow.xml:38, JustX=RIGHT ResizeY=100). Plan SK2 lead decision 54.",
            "xSLIMFIREpopups.xml:29,53 ChatInfoViewPopup and GroupChatInfoViewPopup X: \"ChatRightOuterEdge.RIGHT-17\" -> \"ResizeChatRight.RIGHT-17\". xSLIMFIRE's chat windows have no ChatRightOuterEdge tile (the same refused anchor as the main window's above); their right outer edge tile is ResizeChatRight (xSLIMFIREchatwindow.xml:45, xSLIMFIREgroupchatwindow.xml:45, JustX=RIGHT ResizeY=100).",
        ],
    },
    xml("stealthx", "legacy/skins/stealthx/StealthX"),
    xml("spacecowboy", "legacy/skins/spacecowboy/Space_Cowboy"),
    xml("total-chaos", "legacy/skins/total-chaos/Total_Chaos"),
    ini("alloy", "legacy/skins/alloy/Alloy"),
    ini("simple-x", "legacy/skins/simple-x/SimpleX"),
    Source {
        id: "combat",
        format: Format::XfireIni,
        from: "legacy/skins/combat/combat",
        corrections: &[],
        credit: Some((
            "https://web.archive.org/web/20100105213412/http://www.xfire.com/downloads/1032/",
            "The Combat skin is an official skin created by Xfire.",
        )),
    },
    ini("xglow", "legacy/skins/xglow/Xglow"),
];

const fn xml(id: &'static str, from: &'static str) -> Source {
    Source {
        id,
        format: Format::XfireXml,
        from,
        corrections: &[],
        credit: None,
    }
}

const fn ini(id: &'static str, from: &'static str) -> Source {
    Source {
        id,
        format: Format::XfireIni,
        from,
        corrections: &[],
        credit: None,
    }
}

/// `source` imported as its request does.
fn import(root: &Path, source: &Source) -> Result<(Vec<u8>, String)> {
    let corrections: Vec<String> = source.corrections.iter().map(|c| (*c).to_owned()).collect();
    use anyhow::Context as _;
    imported(&Request {
        format: source.format,
        from: &root.join(source.from),
        id: source.id,
        credit: source.credit,
        corrections: &corrections,
        dry_run: false,
    })
    .with_context(|| format!("built-in {} from {}", source.id, source.from))
}

/// Every source imported, each on its own thread (the imports share
/// nothing and each is deterministic), in [`SOURCES`] order. Alloy's
/// contrast walk alone takes most of a run's time.
fn import_all(root: &Path) -> Vec<(&'static Source, Result<(Vec<u8>, String)>)> {
    std::thread::scope(|s| {
        let running: Vec<_> = SOURCES
            .iter()
            .map(|source| (source, s.spawn(move || import(root, source))))
            .collect();
        running
            .into_iter()
            .map(|(source, h)| {
                let done = h.join().unwrap_or_else(|_| {
                    Err(anyhow::anyhow!(
                        "built-in {}: the import panicked",
                        source.id
                    ))
                });
                (source, done)
            })
            .collect()
    })
}

/// Writes every built-in pack and its NOTICE from its recorded source.
///
/// # Errors
/// An unreadable source tree, a refused import or an unwritable file.
pub fn import_builtins(root: &Path) -> Result<()> {
    for (source, done) in import_all(root) {
        let (pack, notice) = done?;
        let dir = root.join(BUILTIN_DIR);
        std::fs::write(dir.join(format!("{}.rkskin", source.id)), &pack)
            .with_context(|| format!("writing {}.rkskin", source.id))?;
        std::fs::write(dir.join(format!("{}.NOTICE", source.id)), notice)
            .with_context(|| format!("writing {}.NOTICE", source.id))?;
        println!("    wrote {BUILTIN_DIR}/{}.rkskin and .NOTICE", source.id);
    }
    Ok(())
}

/// The first entry two packages differ in: one only one holds, or one
/// whose bytes differ; `None` when every entry is the same (the archives
/// then differ in their framing alone).
fn first_difference(committed: &[u8], fresh: &[u8]) -> Result<Option<String>> {
    let (a, b) = (
        rekindle_skin::package::read(committed).context("reading the committed pack")?,
        rekindle_skin::package::read(fresh).context("reading the fresh import")?,
    );
    let (mut a, mut b) = (a.files().peekable(), b.files().peekable());
    loop {
        match (a.peek(), b.peek()) {
            (None, None) => return Ok(None),
            (Some((n, _)), None) => return Ok(Some(format!("{n}: only in the committed pack"))),
            (None, Some((n, _))) => return Ok(Some(format!("{n}: only in the fresh import"))),
            (Some((na, da)), Some((nb, db))) => match na.cmp(nb) {
                std::cmp::Ordering::Less => {
                    return Ok(Some(format!("{na}: only in the committed pack")))
                }
                std::cmp::Ordering::Greater => {
                    return Ok(Some(format!("{nb}: only in the fresh import")))
                }
                std::cmp::Ordering::Equal if da != db => {
                    return Ok(Some(format!("{na}: its bytes differ")))
                }
                std::cmp::Ordering::Equal => {
                    a.next();
                    b.next();
                }
            },
        }
    }
}

/// Imports every built-in from its recorded source and fails on any
/// committed pack or NOTICE that differs from what the importer writes.
///
/// # Errors
/// A pack or NOTICE that differs (naming the pack and its first differing
/// entry), a source that no longer imports, or an unreadable file.
pub fn check_builtin_sources(root: &Path) -> Result<()> {
    let mut stale = Vec::new();
    for (source, done) in import_all(root) {
        let (pack, notice) = done?;
        let dir = root.join(BUILTIN_DIR);
        let path = dir.join(format!("{}.rkskin", source.id));
        let committed =
            std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
        if committed != pack {
            let at = first_difference(&committed, &pack)?
                .unwrap_or_else(|| "the archive framing (every entry is the same)".to_owned());
            stale.push(format!(
                "{}: {}.rkskin differs from its import (blake3 {} committed, {} imported); first: {at}",
                source.id,
                source.id,
                blake3::hash(&committed).to_hex(),
                blake3::hash(&pack).to_hex()
            ));
        }
        let notice_path = dir.join(format!("{}.NOTICE", source.id));
        let committed = std::fs::read_to_string(&notice_path)
            .with_context(|| format!("reading {}", notice_path.display()))?;
        if committed != notice {
            let line = committed
                .lines()
                .zip(notice.lines())
                .position(|(a, b)| a != b)
                .unwrap_or_else(|| committed.lines().count().min(notice.lines().count()))
                + 1;
            stale.push(format!(
                "{}: {}.NOTICE differs from its import, first at line {line}",
                source.id, source.id
            ));
        }
    }
    if !stale.is_empty() {
        for s in &stale {
            println!("    ✗ {s}");
        }
        bail!(
            "{} built-in file(s) are not what their recorded sources import; run `cargo xtask import-builtins`",
            stale.len()
        );
    }
    println!(
        "    OK: {} built-in packs are what their sources import",
        SOURCES.len()
    );
    Ok(())
}

#[cfg(test)]
#[path = "builtin_sources_tests.rs"]
mod tests;
