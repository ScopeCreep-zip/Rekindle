//! An image the `skin://` scheme serves by its BLAKE3 address
//! ([`super::File::Image`]): one of the package's own files, the still of
//! an animated region image, or a Disabled copy the serve made.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use rekindle_types::dto::skin::SkinError;

use super::{files, projection, unreadable};
use crate::package::{self, Package};
use crate::regions::still;
use crate::{builtin, manifest};

/// The checked ZIP and an index of the shipped files' content addresses.
pub(super) struct BuiltinArchive {
    pub(super) package: Package<'static>,
    by_ext: BTreeMap<String, BTreeMap<String, &'static [u8]>>,
}

impl BuiltinArchive {
    fn read(bytes: &'static [u8]) -> Result<Self, SkinError> {
        let package = package::read(bytes)?;
        let mut by_ext = BTreeMap::<String, BTreeMap<_, _>>::new();
        for (name, data) in package.files() {
            if let Some((_, ext)) = name.rsplit_once('.') {
                by_ext
                    .entry(ext.to_owned())
                    .or_default()
                    .entry(blake3::hash(data).to_hex().to_string())
                    .or_insert(data);
            }
        }
        Ok(Self { package, by_ext })
    }

    pub(super) fn named(&self, hash: &str, ext: &str) -> Option<&'static [u8]> {
        self.by_ext.get(ext)?.get(hash).copied()
    }
}

type ArchiveSlot = OnceLock<Result<BuiltinArchive, SkinError>>;
static ARCHIVES: [ArchiveSlot; builtin::PACKS.len()] =
    [const { OnceLock::new() }; builtin::PACKS.len()];

pub(super) fn archive(index: usize) -> Result<&'static BuiltinArchive, SkinError> {
    ARCHIVES[index]
        .get_or_init(|| BuiltinArchive::read(builtin::PACKS[index].bytes))
        .as_ref()
        .map_err(Clone::clone)
}

/// The `ext` image of the canonical package `bytes` at `address` whose
/// bytes have address `hash`; `Ok(None)` for one it neither holds nor makes.
pub(super) fn named(
    bytes: &[u8],
    address: &str,
    hash: &str,
    ext: &str,
) -> Result<Option<Vec<u8>>, SkinError> {
    if let Some((index, _)) = projection::embedded(bytes, address) {
        let archive = archive(index)?;
        if let Some(data) = archive.named(hash, ext) {
            return Ok(Some(data.to_vec()));
        }
        return derived(bytes, &archive.package, address, hash, ext);
    }

    let p = package::read(bytes)?;
    let found = p
        .files()
        .find(|(name, data)| {
            name.rsplit_once('.').map(|(_, e)| e) == Some(ext)
                && blake3::hash(data).to_hex().as_str() == hash
        })
        .map(|(_, data)| data.to_vec());
    if found.is_some() {
        return Ok(found);
    }
    derived(bytes, &p, address, hash, ext)
}

fn derived(
    bytes: &[u8],
    p: &Package<'_>,
    address: &str,
    hash: &str,
    ext: &str,
) -> Result<Option<Vec<u8>>, SkinError> {
    if ext != "png" {
        return Ok(None);
    }
    match still_named(p, hash)? {
        Some(still) => Ok(Some(still)),
        None => made_named(bytes, p, address, hash),
    }
}

/// The still (`skin_css`'s reduced-motion first frame, [`still::stills`])
/// of the package's animated region image whose PNG has address `hash`.
fn still_named(p: &Package<'_>, hash: &str) -> Result<Option<Vec<u8>>, SkinError> {
    let m = manifest::parse(p)?;
    let stills = still::stills(&m, &files(p)).map_err(|e| unreadable(&e.to_string()))?;
    Ok(stills
        .into_values()
        .find(|png| blake3::hash(png).to_hex().as_str() == hash))
}

/// The projected image whose PNG has address `hash`, made as
/// [`super::stylesheet`] makes it.
fn made_named(
    bytes: &[u8],
    p: &Package<'_>,
    address: &str,
    hash: &str,
) -> Result<Option<Vec<u8>>, SkinError> {
    let projection = projection::get(bytes, p, address)?;
    Ok(projection
        .1
        .values()
        .find(|png| blake3::hash(png).to_hex().as_str() == hash)
        .cloned())
}
