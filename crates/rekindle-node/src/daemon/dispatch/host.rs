//! What the Host answers of itself and of all it holds: the activity feed
//! (plan E7.15, IV2), Infoviews, the local search, the audit log and links
//! (plan E1.1), the network, this device's prekeys, the agents and their
//! policy.

use std::future::{ready, Future};
use std::sync::Arc;

use rekindle_ipc::protocol::host::{
    ActivityList, AgentRegister, AgentRevoke, AuditExport, AuditVerify, InfoviewGet,
    IntentListHeld, LinkOpen, LocalSearch, NetworkPeers, NetworkStatus, PermissionCatalogue,
    PolicyReload, PrekeyStatus,
};
use rekindle_ipc::protocol::{Answer, Handle, HostRequest, IpcResponse, Refusal};
use rekindle_ipc::server::DAEMON_AGENT_NAME;
use rekindle_records::port::RouteClass;
use rekindle_transport::{AttachmentState, TransportNode};
use rekindle_types::display::{CircuitSummary, NetworkState};
use rekindle_types::dto::audit::{AuditEntryView, AuditExported, AuditVerified};
use rekindle_types::dto::local_search::LocalSearchResult;
use rekindle_types::subscription_events::{OwnRouteDownSet, RouteAvailability};

use super::{DaemonContext, StateServes};
use crate::daemon::{clients, DaemonState};

/// Route one request about the Host: the router's one arm for the domain.
pub(super) async fn route(
    ctx: &DaemonContext,
    state: DaemonState,
    request: HostRequest,
) -> IpcResponse {
    request.route(&Own { ctx, state }).await
}

/// What answers every request about the Host. Each says what it needs: the
/// catalogue is served in any state, an agent is registered as soon as an
/// identity's vault is open, and the rest need an unlocked identity.
struct Own<'a> {
    ctx: &'a DaemonContext,
    state: DaemonState,
}

impl Own<'_> {
    /// The unlocked identity's database and public key.
    fn identity(&self) -> Result<(rekindle_db::Db, String), Refusal> {
        self.state.queryable()?;
        self.ctx.require_identity()
    }

    fn transport(&self) -> Result<Arc<TransportNode>, Refusal> {
        self.state.queryable()?;
        self.ctx.require_transport()
    }
}

/// `error` as the refusal of a request that failed.
fn failed(error: String) -> Refusal {
    Refusal::new(500, error)
}

/// What we already hold, read from the identity's database only
/// (`rekindle_db::repo::search::local_search`): no scope reaches the
/// network, since there is no directory to ask.
impl Handle<LocalSearch> for Own<'_> {
    async fn handle(&self, r: LocalSearch) -> Answer<LocalSearch> {
        let (db, owner) = self.identity()?;
        db.call(move |conn| {
            rekindle_db::repo::search::local_search(conn, &owner, &r.scope, &r.query)
        })
        .await
        .map(|hits| LocalSearchResult { hits })
        .map_err(|e| Refusal::new(500, format!("local search failed: {e}")))
    }
}

impl Handle<PrekeyStatus> for Own<'_> {
    async fn handle(&self, _: PrekeyStatus) -> Answer<PrekeyStatus> {
        self.state.queryable()?;
        let host = crate::host::adapters::friends::HostFriends::of(self.ctx);
        super::friends::answered(rekindle_transport::operations::prekeys::status(&host).await)
    }
}

/// One page of the feed, newest first, names resolved now.
impl Handle<ActivityList> for Own<'_> {
    async fn handle(&self, r: ActivityList) -> Answer<ActivityList> {
        let (db, owner) = self.identity()?;
        let rows = db
            .call(move |conn| rekindle_db::repo::activity::page(conn, &owner, r.before, r.limit))
            .await
            .map_err(|e| Refusal::new(500, format!("activity feed not read: {e}")))?;
        Ok(crate::host::activity::items(self.ctx, rows))
    }
}

impl Handle<InfoviewGet> for Own<'_> {
    async fn handle(&self, r: InfoviewGet) -> Answer<InfoviewGet> {
        self.state.queryable()?;
        crate::host::infoview::get(self.ctx, r.subject, r.window).await
    }
}

/// A broken chain also raises the tamper signal.
impl Handle<AuditVerify> for Own<'_> {
    async fn handle(&self, _: AuditVerify) -> Answer<AuditVerify> {
        let (db, owner) = self.identity()?;
        Ok(
            match crate::host::audit_alert::verify(self.ctx, &db, &owner).await {
                rekindle_audit::Verified::Intact { length } => AuditVerified::Intact { length },
                rekindle_audit::Verified::Broken { length, at, detail } => {
                    AuditVerified::Broken { length, at, detail }
                }
            },
        )
    }
}

/// Once its review was committed: the entries after `since`, MACs as hex,
/// written to `path`.
impl Handle<AuditExport> for Own<'_> {
    async fn handle(&self, r: AuditExport) -> Answer<AuditExport> {
        let (db, owner) = self.identity()?;
        let entries: Vec<AuditEntryView> = crate::host::audit::export(&db, &owner, r.since)
            .await
            .map_err(failed)?
            .into_iter()
            .map(|entry| AuditEntryView {
                cursor: entry.cursor,
                prev_mac: hex::encode(entry.prev_mac),
                mac: hex::encode(entry.mac),
                at_ms: entry.record.at_ms,
                actor_pub: entry.record.actor_pub,
                kind: format!("{:?}", entry.record.kind),
                payload: entry.record.payload,
            })
            .collect();
        crate::host::audit::write_export(&r.path, &entries)
            .await
            .map_err(failed)?;
        Ok(AuditExported {
            path: r.path,
            entries: entries.len() as u64,
        })
    }
}

/// Once its review was committed: the normalized URL, which the shell opens
/// in the system browser.
impl Handle<LinkOpen> for Own<'_> {
    fn handle(&self, r: LinkOpen) -> impl Future<Output = Answer<LinkOpen>> + Send {
        ready(
            rekindle_link_preview::https_url(&r.url)
                .map(|url| url.as_str().to_owned())
                .map_err(|e| Refusal::new(400, format!("invalid link: {e}"))),
        )
    }
}

impl Handle<NetworkStatus> for Own<'_> {
    fn handle(&self, _: NetworkStatus) -> impl Future<Output = Answer<NetworkStatus>> + Send {
        ready(self.state.queryable().map(|()| network_state(self.ctx)))
    }
}

/// How the node stands on the network. With no node it is detached, which is
/// an answer and not a failure.
fn network_state(ctx: &DaemonContext) -> NetworkState {
    let (own_records, own_records_error) = ctx.friend_stores.own_records.get().phase();
    let detached = NetworkState {
        attachment_state: AttachmentState::Detached.to_string(),
        is_attached: false,
        public_internet_ready: false,
        general_route: RouteAvailability::Idle,
        media_route: RouteAvailability::Idle,
        can_write: ctx.lifecycle.state().can_write(),
        bars: ctx.network_strength.shown(),
        own_records,
        own_records_error,
        route_paused: None,
        own_route_down: OwnRouteDownSet::default(),
        uptime_secs: 0,
        peer_count: 0,
        route_age_secs: None,
        circuit_summary: CircuitSummary::default(),
    };
    let Ok(transport) = ctx.require_transport() else {
        return detached;
    };
    let now = transport.status_snapshot();
    let media = transport.routes().own_state(RouteClass::Media);
    let media_route = media.borrow().availability();
    NetworkState {
        attachment_state: now.attachment,
        is_attached: now.is_attached,
        public_internet_ready: now.public_internet_ready,
        general_route: now.general_route,
        media_route,
        route_paused: now.route_paused,
        own_route_down: now.own_route_down,
        uptime_secs: now.uptime_secs,
        peer_count: now.peer_count,
        route_age_secs: now.route_age_secs,
        circuit_summary: transport.peers().read().circuit_summary(),
        ..detached
    }
}

impl Handle<NetworkPeers> for Own<'_> {
    fn handle(&self, _: NetworkPeers) -> impl Future<Output = Answer<NetworkPeers>> + Send {
        ready(
            self.transport()
                .map(|transport| transport.peers().read().snapshot()),
        )
    }
}

/// Install the separate key an administrator approved in the Host's review.
impl Handle<AgentRegister> for Own<'_> {
    async fn handle(&self, r: AgentRegister) -> Answer<AgentRegister> {
        clients::register_agent(
            self.ctx,
            &r.public_key,
            &r.name,
            r.agent_type,
            &r.capabilities,
        )
        .await
    }
}

/// The daemon's own registration is not revocable: it is how the bus routes
/// every request.
impl Handle<AgentRevoke> for Own<'_> {
    async fn handle(&self, r: AgentRevoke) -> Answer<AgentRevoke> {
        if r.name == DAEMON_AGENT_NAME {
            return Err(Refusal::new(
                409,
                "the daemon's own registration cannot be revoked",
            ));
        }
        clients::revoke(self.ctx, &r.name).await
    }
}

/// Through the Host's one loader: the system layer, then the user layer,
/// each only tightening. A layer that does not parse fails the reload and
/// leaves the active policy unchanged.
impl Handle<PolicyReload> for Own<'_> {
    fn handle(&self, _: PolicyReload) -> impl Future<Output = Answer<PolicyReload>> + Send {
        ready(
            crate::host::policy::load_layered(&self.ctx.config_dir)
                .map(|policy| *self.ctx.policy.write() = policy)
                .map_err(|e| failed(e.to_string())),
        )
    }
}

impl Handle<PermissionCatalogue> for Own<'_> {
    fn handle(
        &self,
        _: PermissionCatalogue,
    ) -> impl Future<Output = Answer<PermissionCatalogue>> + Send {
        ready(Ok(
            rekindle_types::dto::permission_catalogue::PermissionCatalogue::current(),
        ))
    }
}

impl Handle<IntentListHeld> for Own<'_> {
    fn handle(&self, _: IntentListHeld) -> impl Future<Output = Answer<IntentListHeld>> + Send {
        ready(Ok(crate::host::held_reviews_of(self.ctx)))
    }
}

#[cfg(test)]
#[path = "host_tests.rs"]
mod tests;
