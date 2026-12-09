//! Local peer-route import associations and bounded RouteChange bookkeeping.

use std::collections::{HashMap, VecDeque};
use std::hash::Hash;

/// Match Veilid's remote-route cache capacity. RouteChange may lag a send
/// failure, so retain a bounded history independently of live imports.
const RECENT_IMPORTS: usize = 1024;

#[derive(Debug)]
enum Recent {
    Forgot(Vec<u8>),
    Reported,
    Reimported,
}

/// One node's live imports and pending eviction notices.
#[derive(Debug)]
pub struct PeerImports<Id> {
    by_blob: HashMap<Vec<u8>, Id>,
    by_id: HashMap<Id, Vec<u8>>,
    recent: HashMap<Id, Recent>,
    recent_order: VecDeque<Id>,
}

impl<Id> Default for PeerImports<Id> {
    fn default() -> Self {
        Self {
            by_blob: HashMap::new(),
            by_id: HashMap::new(),
            recent: HashMap::new(),
            recent_order: VecDeque::new(),
        }
    }
}

impl<Id: Clone + Eq + Hash> PeerImports<Id> {
    /// Return the cached id or perform one local import.
    ///
    /// # Errors
    /// The underlying import failed.
    pub fn get_or_import<E>(
        &mut self,
        blob: &[u8],
        import: impl FnOnce() -> Result<Id, E>,
    ) -> Result<Id, E> {
        if let Some(id) = self.by_blob.get(blob) {
            return Ok(id.clone());
        }
        let id = import()?;
        if let Some(previous) = self.by_id.insert(id.clone(), blob.to_vec()) {
            self.by_blob.remove(&previous);
        }
        self.by_blob.insert(blob.to_vec(), id.clone());
        if matches!(self.recent.get(&id), Some(Recent::Reported)) {
            self.remember(id.clone(), Recent::Reimported);
        }
        Ok(id)
    }

    /// Drop a failed association, retaining enough history to identify a
    /// later RouteChange even when no send has re-imported the blob yet.
    pub fn forget_after_failure(&mut self, id: &Id) {
        if let Some(blob) = self.remove_live(id) {
            self.remember(id.clone(), Recent::Forgot(blob));
        }
    }

    /// Handle the event by id. Veilid reuses the id and sends no import
    /// generation in RouteChange, so a same-id import that raced ahead
    /// of the callback is forgotten conservatively. A future dispatch can
    /// then report a re-import known to have followed the callback.
    pub fn reported_dead(&mut self, id: &Id) -> Option<Vec<u8>> {
        let blob = match self.remove_live(id) {
            Some(blob) => blob,
            None => match self.recent.get(id) {
                Some(Recent::Forgot(blob)) => blob.clone(),
                _ => return None,
            },
        };
        self.remember(id.clone(), Recent::Reported);
        Some(blob)
    }

    /// Claim the first dispatch over a blob imported after its death report.
    pub fn take_reimported(&mut self, id: &Id) -> bool {
        matches!(self.recent.get(id), Some(Recent::Reimported)) && self.remove_recent(id).is_some()
    }

    fn remove_live(&mut self, id: &Id) -> Option<Vec<u8>> {
        let blob = self.by_id.remove(id)?;
        self.by_blob.remove(&blob);
        Some(blob)
    }

    fn remove_recent(&mut self, id: &Id) -> Option<Recent> {
        let note = self.recent.remove(id)?;
        self.recent_order.retain(|key| key != id);
        Some(note)
    }

    fn remember(&mut self, id: Id, note: Recent) {
        self.remove_recent(&id);
        self.recent_order.push_back(id.clone());
        self.recent.insert(id, note);
        if self.recent.len() > RECENT_IMPORTS {
            let oldest = self.recent_order.pop_front().expect("history is nonempty");
            self.recent.remove(&oldest);
        }
    }
}

#[cfg(test)]
#[path = "peer_imports_tests.rs"]
mod tests;
