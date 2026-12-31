//! The requests about the Host: Infoviews, the feed, the local search, the
//! audit log, links and the agents.

use rekindle_ipc::noise_keys::validate_agent_name;
use rekindle_ipc::protocol::host::{
    ActivityList, AgentRegister, AgentRevoke, AuditExport, InfoviewGet, LinkOpen, LocalSearch,
};
use rekindle_ipc::protocol::{AgentCapability, HostRequest, InfoviewSubject, Refusal};

use super::{local_search, page, public_key, Checked};

pub(super) fn check(request: &HostRequest) -> Checked {
    match request {
        HostRequest::LocalSearch(LocalSearch { scope, query }) => local_search::check(scope, query),
        HostRequest::InfoviewGet(InfoviewGet { subject, window }) => infoview(subject, window),
        // Any row id is a cursor; one no longer stored answers nothing.
        HostRequest::ActivityList(ActivityList { before: _, limit }) => page(u32::from(*limit)),
        HostRequest::AuditExport(AuditExport { since: _, path }) => {
            if path.is_empty() || !std::path::Path::new(path).is_absolute() {
                return Err(Refusal::new(400, "expected an absolute export path"));
            }
            Ok(())
        }
        HostRequest::LinkOpen(LinkOpen { url }) => rekindle_link_preview::https_url(url)
            .map(drop)
            .map_err(|e| Refusal::new(400, format!("invalid link: {e}"))),
        HostRequest::AgentRegister(AgentRegister {
            public_key: key,
            name,
            agent_type: _,
            capabilities: declared,
        }) => {
            // Bus credentials are raw Noise keys, not identity identifiers.
            // Grant storage canonicalizes their hex spelling after decoding.
            let mut decoded = [0_u8; 32];
            hex::decode_to_slice(key, &mut decoded)
                .map_err(|_| Refusal::new(400, "invalid agent public key"))?;
            agent_name(name)?;
            capabilities(declared)
        }
        HostRequest::AgentRevoke(AgentRevoke { name }) => agent_name(name),
        HostRequest::PrekeyStatus(_)
        | HostRequest::AuditVerify(_)
        | HostRequest::NetworkStatus(_)
        | HostRequest::NetworkPeers(_)
        | HostRequest::PolicyReload(_)
        | HostRequest::PermissionCatalogue(_)
        | HostRequest::IntentListHeld(_) => Ok(()),
    }
}

/// A window label is the shell's own short name; a subject names a friend by
/// key, a group by id, a community by anchor or name.
fn infoview(subject: &InfoviewSubject, window: &str) -> Checked {
    if window.is_empty() || window.len() > crate::host::infoview::MAX_WINDOW_LABEL {
        return Err(Refusal::new(400, "invalid window label"));
    }
    match subject {
        InfoviewSubject::Friend { public_key: key } => public_key(key, "public key"),
        InfoviewSubject::Community { community } => super::community(community),
        InfoviewSubject::Own
        | InfoviewSubject::Selection
        | InfoviewSubject::FriendGroup { .. }
        | InfoviewSubject::GroupDm { .. } => Ok(()),
    }
}

fn agent_name(name: &str) -> Checked {
    validate_agent_name(name).map_err(|e| Refusal::new(400, format!("invalid agent name: {e}")))
}

/// Each capability is one of the closed vocabulary ([`AgentCapability`]),
/// declared once.
fn capabilities(declared: &[String]) -> Checked {
    let mut seen = std::collections::HashSet::new();
    for capability in declared {
        let Some(parsed) = AgentCapability::parse(capability) else {
            return Err(Refusal::new(
                400,
                format!("unknown capability '{capability}'"),
            ));
        };
        if !seen.insert(parsed) {
            return Err(Refusal::new(
                400,
                format!("capability '{capability}' declared twice"),
            ));
        }
    }
    Ok(())
}
