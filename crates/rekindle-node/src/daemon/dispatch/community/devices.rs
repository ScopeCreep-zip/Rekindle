//! Device-key acts in a community (ADR 0022, plan E3.2 S7d-keys K5): enrol
//! this device, re-enrol it everywhere, retire one of our device keys, or
//! co-sign a member's fork-answering key back in. All are intent-gated
//! (`EnrolDevice` and `RetireDevice` TrustChanging, `ReadmitDevice`
//! Consequential) before they reach here.

use rekindle_governance_runtime::GovernanceRuntimeError;
use rekindle_ipc::protocol::community::lifecycle::{
    CommunityDeviceEnrol, CommunityDeviceReEnrol, CommunityDeviceReadmit, CommunityDeviceRetire,
};
use rekindle_ipc::protocol::{Answer, Handle, Refusal};
use rekindle_types::dto::community_acts::{
    CommunityReEnrolled, DeviceEnrolled, DeviceReEnrolled, EntryWritten,
};
use rekindle_types::id::PseudonymKey;
use rekindle_types::key_format;

use super::{written, Communities};
use crate::daemon::dispatch::runtime_refused;

/// Why a device act did not happen; the Host's own reason stands alone.
fn refused(e: &GovernanceRuntimeError, what: &str) -> Refusal {
    match e {
        GovernanceRuntimeError::DeviceActRefused(reason) => Refusal::new(409, *reason),
        e => runtime_refused(e, what),
    }
}

/// A device key from a request, in hex.
fn device_key(hex_key: &str) -> Result<[u8; 32], Refusal> {
    key_format::public_key_hex(hex_key)
        .map(|key| key.to_bytes())
        .map_err(|e| Refusal::new(400, format!("invalid device key: {e}")))
}

impl Handle<CommunityDeviceEnrol> for Communities<'_> {
    async fn handle(&self, r: CommunityDeviceEnrol) -> Answer<CommunityDeviceEnrol> {
        let community = self.anchor(&r.anchor)?;
        let (outcome, key) = Box::pin(self.governance().enrol_device(&community))
            .await
            .map_err(|e| refused(&e, "device enrolment"))?;
        let EntryWritten {
            pending,
            held_op_id,
        } = written(&outcome);
        Ok(DeviceEnrolled {
            device_key: hex::encode(key),
            pending,
            held_op_id,
        })
    }
}

/// One `DeviceReEnrol` in every community this data root holds.
impl Handle<CommunityDeviceReEnrol> for Communities<'_> {
    async fn handle(&self, _: CommunityDeviceReEnrol) -> Answer<CommunityDeviceReEnrol> {
        let communities = Box::pin(self.governance().re_enrol_everywhere())
            .await
            .map_err(|e| refused(&e, "device re-enrolment"))?;
        if communities.is_empty() {
            return Err(Refusal::new(409, "no community holds this device's key"));
        }
        let re_enrolled = communities
            .into_iter()
            .map(|(community, outcome)| match outcome {
                Ok(outcome) => {
                    let EntryWritten {
                        pending,
                        held_op_id,
                    } = written(&outcome);
                    CommunityReEnrolled {
                        community,
                        pending,
                        held_op_id,
                        error: None,
                    }
                }
                Err(e) => CommunityReEnrolled {
                    community,
                    pending: false,
                    held_op_id: None,
                    error: Some(e.to_string()),
                },
            })
            .collect();
        Ok(DeviceReEnrolled { re_enrolled })
    }
}

impl Handle<CommunityDeviceRetire> for Communities<'_> {
    async fn handle(&self, r: CommunityDeviceRetire) -> Answer<CommunityDeviceRetire> {
        let community = self.anchor(&r.anchor)?;
        let key = device_key(&r.device_key)?;
        Box::pin(self.governance().retire_device(&community, key))
            .await
            .map(|outcome| written(&outcome))
            .map_err(|e| refused(&e, "retire device"))
    }
}

impl Handle<CommunityDeviceReadmit> for Communities<'_> {
    async fn handle(&self, r: CommunityDeviceReadmit) -> Answer<CommunityDeviceReadmit> {
        let community = self.anchor(&r.anchor)?;
        let member = key_format::pseudonym_hex(&r.member)
            .map(|key| PseudonymKey(key.to_bytes()))
            .map_err(|e| Refusal::new(400, format!("invalid member key: {e}")))?;
        let key = device_key(&r.device_key)?;
        Box::pin(self.governance().readmit_device(&community, member, key))
            .await
            .map(|outcome| written(&outcome))
            .map_err(|e| refused(&e, "re-admit device"))
    }
}
