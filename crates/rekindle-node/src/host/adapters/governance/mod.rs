//! The Host's governance adapter (plan E3.1 B1): one implementation of
//! `rekindle_governance_runtime::GovernanceRuntimeDeps` over the
//! [`DaemonContext`] — its community store (`host::community::store`),
//! database, vault, transport and journal — used by both hosts. It replaces
//! the daemon's `daemon/governance_adapter/` and the desktop's (B1/B2; the
//! desktop's copy deleted at B2f), and the login stages that drive hydration
//! over it are C1 (`loader`, the warm cache) and C2a (`login_stage`, the
//! network part; `catchup` the history catch-up it schedules).
//!
//! File split: this module holds the struct, constructor and shared
//! helpers; `state_reads` / `state_mutations` / `dht` / `roles` / `events`
//! hold the bodies; `lifecycle` holds the gossip, permission, join and
//! hydration bodies (its `governance_entries_cache` save is what C1's warm
//! restore reads back); `registry` the discovered members and the stored registry keypair
//! (B2d); `membership` / `membership_route` the membership control
//! messages and `state_builder` a created community's state (B2e); `mek` the key installs, which move to the MEK
//! adapters at E3.5; `community_sync` the sync loop's community phase, `invite_expiry` the
//! invite expiry timer and `mek_recovery` the key catch-up (C2b); `game_servers` a community's game servers (H1); `deps_impl` is the single trait impl and delegates; `create_leave` and `views` the
//! community window's create, leave and reads (E3.1 D1b); `audit` / `audit_rows` the audit log
//! and the notification default (F4).

use std::sync::Arc;

use rekindle_governance_runtime::GovernanceRuntimeError;
use rekindle_transport::TransportNode;

use crate::daemon::dispatch::DaemonContext;

mod anti_entropy_loop;
pub mod audit;
mod audit_rows;
pub(crate) mod automod_rules;
pub(super) mod capability_words;
mod catchup;
mod co_create;
mod community_events;
mod community_info;
pub(crate) mod community_pictures;
pub(crate) mod community_profile;
pub use community_profile::shown_name;
mod community_profile_edit;
pub(crate) mod community_sync;
mod create_leave;
pub mod deps_impl;
mod devices;
mod dht;
mod event_control;
mod event_reminders;
mod event_rsvps;
mod hold_end;
mod key_status;
pub(crate) mod member_calls;
mod member_history_ad_loop;
mod member_routes_loop;
mod re_enrol;
mod retirement_pointer;
mod successor;
mod transfer;
pub(crate) use co_create::PendingCreations;
pub(crate) use community_info::InfoEdit;
pub(crate) use create_leave::ForgetError;
pub(crate) use hold_end::HoldEnd;
pub(crate) use invites::invite_fingerprint;
pub(crate) use views::{op_publications, removal_display};
pub(crate) mod channel_admin;
pub(crate) mod channel_message_ops;
pub(crate) mod channel_messages;
pub(crate) mod channel_outbox;
pub(crate) mod channel_typing;
mod events;
pub(crate) mod game_servers;
mod invite_expiry;
pub(crate) mod invites;
mod join;
mod join_bootstrap;
pub(crate) mod join_inbox;
mod joiner_key;
pub(crate) use join::JoinLocks;
pub(crate) use join_bootstrap::{Exchange, JoinFailure};
pub(crate) mod key_drop;
mod key_history;
mod lifecycle;
pub(crate) mod loader;
pub(crate) mod login_stage;
mod mek;
mod mek_recovery;
mod mek_request;
pub mod mek_transfer;
pub use mek_request::MekRequest;
mod member_events;
mod member_route_cache;
mod route_probe;
#[cfg(feature = "netsim-entry")]
pub use member_calls::MemberCallError;
mod membership;
mod membership_roster;
mod membership_route;
mod on_screen;
pub(crate) mod onboarding;
pub(crate) mod onboarding_map;
mod op_publish;
mod op_record_owner;
mod ops;
mod own_pages;
mod own_record_watch;
mod own_removal;
mod permission_events;
pub(crate) mod pins;
pub mod projection;
mod publication;
mod registry;
mod registry_watch;
mod relayed_ingest;
pub(crate) mod removal_posts;
mod removal_watch;
mod restore;
pub(crate) mod search;
mod segment_request;
mod table_events;
mod thread_events;

mod checkpoint_rows;
mod checkpoint_state;
mod frontier;
mod head_advanced;
pub mod moderation;
mod op_store;
pub mod role_ops;
mod roles;
pub(crate) mod slot_heads;
mod state_builder;
pub(crate) mod state_mutations;
mod state_reads;
mod unlock_barrier_loop;
pub(crate) mod unread;
pub(crate) mod view_gain;
pub(crate) mod views;
mod voice_events;
mod watch;
mod watch_relay;
pub mod watch_ring;

/// The Host, as the governance runtime sees it.
#[derive(Clone)]
pub struct HostGovernance {
    pub(crate) ctx: Arc<DaemonContext>,
}

impl HostGovernance {
    /// The Host over `ctx`.
    pub(crate) fn new(ctx: Arc<DaemonContext>) -> Self {
        Self { ctx }
    }

    /// The context this adapter runs over.
    pub(crate) fn context(&self) -> &DaemonContext {
        &self.ctx
    }

    /// The transport node, or a typed error when Veilid has not started.
    ///
    /// Every DHT-facing trait method needs this, and the failure is
    /// always the same: the daemon accepted a request before/after the
    /// node was up. `Adapter` rather than a bespoke variant so the
    /// message reaches the IPC client verbatim.
    pub(super) fn transport(&self) -> Result<Arc<TransportNode>, GovernanceRuntimeError> {
        self.ctx
            .transport
            .read()
            .clone()
            .ok_or_else(|| GovernanceRuntimeError::Adapter("transport not started".into()))
    }
}

impl crate::host::Host {
    /// The governance runtime's deps over this Host.
    #[must_use]
    pub fn governance(&self) -> HostGovernance {
        HostGovernance::new(Arc::clone(&self.ctx))
    }
}

pub(crate) use ops::store_op_and_head;
