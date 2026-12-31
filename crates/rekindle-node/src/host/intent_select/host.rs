//! The facts of a request about the Host: an audit export, a link and the
//! agents.

use rekindle_idempotency::intent_gate::Selection;
use rekindle_ipc::protocol::host::{AgentRegister, AgentRevoke, LinkOpen};
use rekindle_ipc::protocol::{HostRequest, Refusal};
use rekindle_types::intent::{IntentKind, Recipient, Reversibility, Subject};

use super::{discloses_ip_address, unlocked_identity};
use crate::daemon::dispatch::DaemonContext;

/// Fill `s` for a request about the Host.
///
/// # Errors
/// A link that is none.
pub(super) fn selection(
    ctx: &DaemonContext,
    request: &HostRequest,
    s: &mut Selection,
) -> Result<(), Refusal> {
    match request {
        HostRequest::AuditExport(_) => s.subject = unlocked_identity(ctx),
        HostRequest::LinkOpen(LinkOpen { url }) => {
            // `validate_request` passed it; the host as the browser will
            // ask for it (punycode for an international name).
            let host = rekindle_link_preview::https_url(url)
                .ok()
                .and_then(|url| url.host_str().map(str::to_owned))
                .ok_or_else(|| Refusal::new(400, "invalid link"))?;
            s.subject = Subject::Link { host: host.clone() };
            discloses_ip_address(s, Recipient::Site { host });
        }
        HostRequest::AgentRegister(AgentRegister {
            name,
            public_key,
            capabilities,
            agent_type: _,
        }) => {
            s.subject = Subject::Named {
                name: format!(
                    "{name} — key {public_key} — capabilities: {}",
                    capabilities.join(", ")
                ),
            };
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::RevokeAgent);
        }
        HostRequest::AgentRevoke(AgentRevoke { name }) => {
            s.subject = Subject::Named { name: name.clone() };
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::RegisterAgent);
        }
        // Reloading the policy is its own subject, and the rest are no
        // intents: the gate never selects them.
        HostRequest::PolicyReload(_)
        | HostRequest::LocalSearch(_)
        | HostRequest::PrekeyStatus(_)
        | HostRequest::ActivityList(_)
        | HostRequest::InfoviewGet(_)
        | HostRequest::AuditVerify(_)
        | HostRequest::NetworkStatus(_)
        | HostRequest::NetworkPeers(_)
        | HostRequest::PermissionCatalogue(_)
        | HostRequest::IntentListHeld(_) => {}
    }
    Ok(())
}
