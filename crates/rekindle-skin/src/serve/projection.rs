//! The served layout and its generated art, shared by all requests for a package.

use std::collections::VecDeque;
use std::sync::{Arc, OnceLock};

use parking_lot::Mutex;

use rekindle_types::dto::skin::{SkinError, SkinManifest};

use crate::package::Package;
use crate::skin_tree::dim::Made;
use crate::{builtin, conform, limits};

type Projection = (SkinManifest, Made);
type Shared = Arc<Projection>;
type BuiltinSlot = OnceLock<Result<Shared, SkinError>>;

static BUILTINS: [BuiltinSlot; builtin::PACKS.len()] =
    [const { OnceLock::new() }; builtin::PACKS.len()];
static ALTERNATE: BuiltinSlot = OnceLock::new();

/// Retain the four most recently used library or login projections whose
/// generated buffers fit within the package size limit. An oversized projection
/// serves the current request without displacing a resident entry. Cached
/// manifests are bounded in count and come from size-limited package manifests.
/// Eviction drops the cache's reference; an active request can finish using it.
const RETAINED_PACKAGES: usize = 4;
static LIBRARY: Mutex<VecDeque<(blake3::Hash, Shared)>> = Mutex::new(VecDeque::new());

#[cfg(test)]
pub(super) static ALTERNATE_BUILDS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

fn build(bytes: &[u8], package: &Package<'_>, address: &str) -> Result<Shared, SkinError> {
    #[cfg(test)]
    if address == conform::address() {
        ALTERNATE_BUILDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    conform::served(bytes, package, address).map(Arc::new)
}

/// The caller has already read the supplied archive. The alternate requires
/// a byte-for-byte match even on a cache hit. For other inputs, use the
/// content hash so a caller-supplied URL address cannot alias different bytes.
pub(crate) fn get(bytes: &[u8], package: &Package<'_>, address: &str) -> Result<Shared, SkinError> {
    #[cfg(test)]
    if crate::work::COLD_SERVE.with(std::cell::Cell::get) {
        return build(bytes, package, address);
    }

    let slot = if address == conform::address() {
        conform::check_source(bytes)?;
        Some(&ALTERNATE)
    } else {
        embedded(bytes, address).map(|(index, _)| &BUILTINS[index])
    };
    if let Some(slot) = slot {
        return slot.get_or_init(|| build(bytes, package, address)).clone();
    }

    let hash = blake3::hash(bytes);
    // Serialize library misses so concurrent requests share one projection
    // and two builds cannot race each other into the same cache slot.
    let mut library = LIBRARY.lock();
    if let Some(index) = library.iter().position(|(key, _)| *key == hash) {
        let entry = library.remove(index).expect("matching cache entry");
        let served = Arc::clone(&entry.1);
        library.push_back(entry);
        return Ok(served);
    }

    let served = build(bytes, package, address)?;
    if served
        .1
        .values()
        .map(|png| png.capacity() as u64)
        .sum::<u64>()
        <= limits::MAX_PACKAGE_BYTES
    {
        if library.len() == RETAINED_PACKAGES {
            library.pop_front();
        }
        library.push_back((hash, Arc::clone(&served)));
    }
    Ok(served)
}

/// A committed archive may be shared only when both the address and bytes
/// match. Symbiosis and its alternate share the archive, but have separate
/// projections.
pub(super) fn embedded(bytes: &[u8], address: &str) -> Option<(usize, &'static builtin::Builtin)> {
    let entry = if address == conform::address() {
        builtin::find(conform::SOURCE)
    } else {
        builtin::by_address(address)
    };
    entry.filter(|(_, pack)| bytes == pack.bytes)
}
