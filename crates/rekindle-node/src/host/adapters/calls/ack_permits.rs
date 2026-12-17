//! Revocable dispatch permits for individual acknowledgement attempts.

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Weak,
};

use parking_lot::Mutex;
use rekindle_codec::capnp_codec::direct::{GroupId, RingBinding, RingRosterMember};

#[derive(Default)]
pub(crate) struct AckPermits {
    pending: Mutex<Vec<Pending>>,
    #[cfg(feature = "netsim-entry")]
    pub(super) sealed: Mutex<Option<SealedAck>>,
}

#[cfg(feature = "netsim-entry")]
type SealedAck = (
    tokio::sync::oneshot::Sender<Vec<u8>>,
    tokio::sync::oneshot::Receiver<()>,
);

struct Pending {
    binding: RingBinding,
    roster: Vec<RingRosterMember>,
    permitted: Weak<AtomicBool>,
}

impl AckPermits {
    pub(super) fn issue(
        &self,
        binding: &RingBinding,
        roster: &[RingRosterMember],
    ) -> Arc<AtomicBool> {
        let permitted = Arc::new(AtomicBool::new(true));
        let mut pending = self.pending.lock();
        pending.retain(|entry| entry.permitted.strong_count() != 0);
        pending.push(Pending {
            binding: binding.clone(),
            roster: roster.to_vec(),
            permitted: Arc::downgrade(&permitted),
        });
        permitted
    }

    pub(crate) fn revoke_all(&self) {
        self.revoke("all", |_| true);
    }

    pub(crate) fn revoke_peer(&self, peer: &str) {
        self.revoke("peer", |entry| entry.binding.initiator == peer);
    }

    pub(crate) fn revoke_roster(&self, group: &GroupId, roster: &[RingRosterMember]) {
        self.revoke("roster", |entry| {
            entry.binding.group_id == *group && entry.roster != roster
        });
    }

    pub(super) fn revoke_call(&self, call: &str) {
        self.revoke("call", |entry| entry.binding.call_id == call);
    }

    pub(super) fn revoke_binding(&self, binding: &RingBinding) {
        self.revoke("binding", |entry| entry.binding == *binding);
    }

    fn revoke(&self, source: &'static str, matches: impl Fn(&Pending) -> bool) {
        let mut revoked = 0_usize;
        self.pending.lock().retain(|entry| {
            let Some(permitted) = entry.permitted.upgrade() else {
                return false;
            };
            if matches(entry) {
                revoked += usize::from(permitted.swap(false, Ordering::SeqCst));
                return false;
            }
            true
        });
        if revoked > 0 {
            tracing::debug!(operation = "dispatch permit revoked", source, revoked);
        }
    }
}

#[cfg(feature = "netsim-entry")]
impl crate::host::Host {
    /// Park the next real ring acknowledgement after it has been sealed.
    pub fn hold_sealed_ring_ack(
        &self,
    ) -> (
        tokio::sync::oneshot::Receiver<Vec<u8>>,
        tokio::sync::oneshot::Sender<()>,
    ) {
        let (sealed, observed) = tokio::sync::oneshot::channel();
        let (release, resume) = tokio::sync::oneshot::channel();
        *self.ctx.group_rings.ack_permits.sealed.lock() = Some((sealed, resume));
        (observed, release)
    }
}
