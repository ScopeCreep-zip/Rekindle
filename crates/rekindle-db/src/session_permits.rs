//! In-memory dispatch permits tied to the identity's committed session binding.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};

use parking_lot::Mutex;

type Permits = HashMap<String, Vec<Weak<AtomicBool>>>;

#[derive(Default)]
pub(crate) struct SessionPermits(Mutex<Permits>);

impl SessionPermits {
    pub(crate) fn register(&self, peer: &str, permit: &Arc<AtomicBool>) {
        let mut entries = self.0.lock();
        entries.retain(|_, permits| {
            permits.retain(|permit| permit.strong_count() != 0);
            !permits.is_empty()
        });
        entries
            .entry(peer.to_owned())
            .or_default()
            .push(Arc::downgrade(permit));
    }

    pub(crate) fn allowed(&self, permit: &AtomicBool) -> bool {
        let _commits = self.0.lock();
        permit.load(Ordering::SeqCst)
    }

    pub(crate) fn complete(&self, permit: &AtomicBool) -> bool {
        let _commits = self.0.lock();
        permit.swap(false, Ordering::SeqCst)
    }

    pub(crate) fn change<T, E>(
        &self,
        peer: &str,
        commit: impl FnOnce(bool) -> Result<(T, bool), E>,
    ) -> Result<T, E> {
        let mut entries = self.0.lock();
        let (result, changed) = commit(entries.contains_key(peer))?;
        if changed {
            let mut revoked = 0_usize;
            for permit in entries
                .remove(peer)
                .into_iter()
                .flatten()
                .filter_map(|p| p.upgrade())
            {
                revoked += usize::from(permit.swap(false, Ordering::SeqCst));
            }
            if revoked > 0 {
                tracing::debug!(
                    operation = "dispatch permit revoked",
                    source = "session change",
                    revoked
                );
            }
        }
        Ok(result)
    }
}
