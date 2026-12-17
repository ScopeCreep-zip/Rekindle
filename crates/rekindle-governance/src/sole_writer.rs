//! Whether this device is the only writer a member's own `M(p)` has ever
//! had in a community (plan E3.3; 163): every device of `p` holds `K_M(p)`
//! and appends to the same `M(p)`/4 channel outbox, so only a device that
//! is the member's one device ever endorsed can read that outbox from its
//! own local copy and miss nothing.

use crate::device_judge::MemberDevices;

impl MemberDevices {
    /// Whether `key` is the only device key this member's set has ever
    /// held: exactly one endorsement, of `key`, with no retirement, fork or
    /// readmit. Any other set answers `false`: a second key (another device
    /// of ours, or a restore onto this identity), a second incarnation of
    /// `key` (a re-enrolment), or a retired key whose appends stay on the
    /// chain. A set that has not yet merged another device's endorsement
    /// still answers `true`; that device's appends are read once the merge
    /// holds it, never lost.
    #[must_use]
    pub fn sole_device(&self, key: &[u8; 32]) -> bool {
        let mut endorsed = self.endorsements.keys();
        let only = matches!(
            (endorsed.next(), endorsed.next()),
            (Some((_, k)), None) if k == key
        );
        only && self.retirements.is_empty() && self.forks.is_empty() && self.readmits.is_empty()
    }
}

#[cfg(test)]
#[path = "sole_writer_tests.rs"]
mod tests;
