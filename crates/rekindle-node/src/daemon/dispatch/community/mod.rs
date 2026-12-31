//! What answers every community request (plan E3.1), one module per concern.
//!
//! The route refuses a request the daemon's state cannot serve, once, from
//! the request's lane; [`Communities::anchor`] resolves the community a
//! request names. A handler does neither again: it calls the Host's adapter
//! and answers its result.

mod activities;
mod attachments;
mod audit;
mod automod;
mod channels;
mod devices;
mod expressions;
mod invites;
mod keys;
mod lifecycle;
mod messages;
mod moderation;
mod onboarding;
mod pins;
mod query;
mod rich;
mod roles;
mod settings;
mod successor;
mod transfer;
mod waiting_room;

use rekindle_governance_runtime::OpOutcome;
use rekindle_ipc::protocol::{CommunityRequest, IpcResponse, Refusal};
use rekindle_types::dto::community_acts::EntryWritten;

use super::DaemonContext;
use crate::daemon::dispatch::StateServes;
use crate::daemon::DaemonState;
use crate::host::adapters::channel::HostChannel;
use crate::host::adapters::governance::HostGovernance;

pub(super) use attachments::refused as files_refused;
#[cfg(all(feature = "webdriver-test", debug_assertions))]
pub(super) use messages::post_skipping_local_permission;
pub(crate) use query::overviews;

/// Route a community request to the handler of its domain.
pub(super) async fn route(
    ctx: &DaemonContext,
    state: DaemonState,
    request: CommunityRequest,
) -> IpcResponse {
    if let Err(refused) = state.serves(request.lane()) {
        return refused.into();
    }
    let community = Communities::of(ctx);
    match request {
        CommunityRequest::Lifecycle(request) => request.route(&community).await,
        CommunityRequest::Settings(request) => request.route(&community).await,
        CommunityRequest::Channels(request) => request.route(&community).await,
        CommunityRequest::Messages(request) => request.route(&community).await,
        CommunityRequest::Unread(request) => request.route(&community).await,
        CommunityRequest::Audit(request) => request.route(&community).await,
        CommunityRequest::Activities(request) => request.route(&community).await,
        CommunityRequest::Members(request) => request.route(&community).await,
        CommunityRequest::Pins(request) => request.route(&community).await,
        CommunityRequest::Rich(request) => request.route(&community).await,
        CommunityRequest::Expressions(request) => request.route(&community).await,
    }
}

/// What answers every community request.
pub(crate) struct Communities<'a> {
    ctx: &'a DaemonContext,
}

impl<'a> Communities<'a> {
    pub(crate) fn of(ctx: &'a DaemonContext) -> Self {
        Self { ctx }
    }

    /// The anchor of the community `named`, by its anchor or its name.
    fn anchor(&self, named: &str) -> Result<String, Refusal> {
        Ok(self.ctx.resolve_community(named)?.anchor)
    }

    /// [`Self::anchor`] for an act that writes to the network at once: a
    /// detached Host refuses it here, which is clearer than a deep write
    /// error.
    fn attached(&self, named: &str) -> Result<String, Refusal> {
        self.ctx.require_transport()?;
        self.anchor(named)
    }

    fn governance(&self) -> HostGovernance {
        super::adapter(self.ctx)
    }

    fn channel(&self) -> HostChannel {
        HostChannel::new(self.ctx)
    }
}

/// `error` as the refusal of an act the community's state does not take.
fn conflict(error: String) -> Refusal {
    Refusal::new(409, error)
}

/// `error` as the refusal of an act that failed.
fn failed(error: String) -> Refusal {
    Refusal::new(500, error)
}

/// A request's 16-byte id in hex, or a refusal naming `what` it is the id of.
fn id16(hex_id: &str, what: &str) -> Result<[u8; 16], Refusal> {
    hex::decode(hex_id)
        .ok()
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or_else(|| Refusal::new(400, format!("invalid {what} id: must be 32 hex characters")))
}

/// Where the entry `outcome` tells of stands.
fn written(outcome: &OpOutcome) -> EntryWritten {
    EntryWritten {
        pending: *outcome == OpOutcome::Pending,
        held_op_id: outcome.held_op_id().map(ToOwned::to_owned),
    }
}

#[cfg(test)]
#[path = "community_tests.rs"]
mod tests;
