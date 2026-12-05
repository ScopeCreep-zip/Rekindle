//! The ready-to-serve files at each immutable built-in address.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use rekindle_types::dto::skin::SkinError;

use super::{files, image, projection, stylesheet, unreadable, Body, File, Stylesheet};
use crate::{builtin, conform, manifest, regions::still};

/// A built-in's stylesheet and its generated images. Shipped images use
/// the archive's shared index, including for the accessible alternate.
pub struct BuiltinFiles {
    stylesheet: Stylesheet,
    archive: &'static image::BuiltinArchive,
    generated: BTreeMap<String, Vec<u8>>,
}

type Slot = OnceLock<Result<BuiltinFiles, SkinError>>;
static BUILTINS: [Slot; builtin::PACKS.len()] = [const { OnceLock::new() }; builtin::PACKS.len()];
static ALTERNATE: Slot = OnceLock::new();

fn source(address: &str) -> Option<(&'static Slot, usize)> {
    if address == conform::address() {
        let (index, _) = builtin::find(conform::SOURCE)?;
        Some((&ALTERNATE, index))
    } else {
        let (index, _) = builtin::by_address(address)?;
        Some((&BUILTINS[index], index))
    }
}

impl BuiltinFiles {
    /// The initialized files for a verified built-in. A cold request can
    /// call [`Self::prepare`] off the async workers.
    pub fn ready(address: &str) -> Option<Result<&'static Self, SkinError>> {
        let (slot, _) = source(address)?;
        Some(slot.get()?.as_ref().map_err(Clone::clone))
    }

    /// Prepare the files once for the helper-validated built-in at `address`.
    /// Returns `None` until the source package has passed the helper check.
    ///
    /// # Errors
    /// The verified package cannot be rendered.
    pub fn prepare(address: &str) -> Result<Option<&'static Self>, SkinError> {
        let Some((slot, index)) = source(address) else {
            return Ok(None);
        };
        let Some(pack) = builtin::cached(index) else {
            return Ok(None);
        };
        slot.get_or_init(|| Self::build(index, pack.bytes, address))
            .as_ref()
            .map(Some)
            .map_err(Clone::clone)
    }

    fn build(index: usize, bytes: &[u8], address: &str) -> Result<Self, SkinError> {
        let archive = image::archive(index)?;
        let projection = projection::get(bytes, &archive.package, address)?;
        let manifest = manifest::parse(&archive.package)?;
        let stills = still::stills(&manifest, &files(&archive.package))
            .map_err(|e| unreadable(&e.to_string()))?;
        let mut generated = BTreeMap::new();
        for png in stills.into_values().chain(projection.1.values().cloned()) {
            generated
                .entry(blake3::hash(&png).to_hex().to_string())
                .or_insert(png);
        }
        Ok(Self {
            stylesheet: stylesheet(bytes, address)?,
            archive,
            generated,
        })
    }

    /// The metadata already built for the stylesheet response.
    #[must_use]
    pub fn stylesheet(&self) -> &Stylesheet {
        &self.stylesheet
    }

    /// Copy just the file named by the request, in the same order as
    /// [`super::body`]: shipped images, reduced-motion stills, projected art.
    #[must_use]
    pub fn body(&self, file: File<'_>) -> Option<Body> {
        match file {
            File::Stylesheet => Some(Body {
                content_type: "text/css; charset=utf-8",
                bytes: self.stylesheet.css.as_bytes().to_vec(),
            }),
            File::Image { hash, ext } => {
                let bytes = self.archive.named(hash, ext).or_else(|| {
                    (ext == "png")
                        .then(|| self.generated.get(hash).map(Vec::as_slice))
                        .flatten()
                })?;
                Some(super::image_body(ext, bytes.to_vec()))
            }
        }
    }
}
