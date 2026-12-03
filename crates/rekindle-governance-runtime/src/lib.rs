//! Phase 18 — community lifecycle orchestration.
//!
//! `rekindle-governance` is a pure Tier-6 CRDT merge engine ("NO I/O.
//! NO async. NO side effects."). This sibling crate layers the
//! async lifecycle ops on top — origin (community creation),
//! bootstrap (fetch origin + governance + members on join), join
//! (single-shot entry + per-stage state machine), segments (Plate
//! Gate segmentation for >255 members), and apply (the bridge that
//! wires `rekindle_governance::merge::apply()` to the in-memory
//! snapshot + UI event emit).
//!
//! The trait surface in `deps.rs` keeps all Tauri/Veilid/SQLite/Stronghold
//! types behind the adapter at `src-tauri/src/services/governance_adapter.rs`.
//! The crate itself never imports `veilid-core`, `tauri`, `rusqlite` or
//! `iota_stronghold`.
//!
//! Modules land in subsequent Phase 18 tasks (#152-#156):
//! - `apply` (task #152) — write_entry pipeline
//! - `origin` (task #153) — community creation
//! - `bootstrap` — the join's bootstrap exchange (`bootstrapResponseV2`)
//! - `segments` (task #155) — Plate Gate
//! - `join` + `join_stages` (task #156) — joiner flow

#![forbid(unsafe_code)]

pub mod admission;
pub mod anchor_walk;
pub mod anti_entropy;
pub mod apply;
pub mod audit;
pub mod bootstrap;
pub mod bootstrap_peers;
pub mod channels;
pub mod checkpoint_hint;
pub mod checkpoint_rows;
pub mod checkpoint_state;
pub mod checkpointing;
pub mod deps;
pub mod device_ops;
pub mod device_re_enrol;
pub mod device_signer;
pub mod dht_hydration;
pub mod error;
pub mod event;
pub mod frontier_exchange;
pub mod genesis;
pub mod hint_chain;
pub mod hinted_walk;
pub mod invite_secrets;
pub mod invites;
pub mod join;
pub mod join_deps;
pub mod join_flow;
pub mod join_frontier;
pub mod join_gate;
pub mod join_inbox;
pub mod join_stages;
pub mod join_walk;
pub mod member_card;
pub mod member_history_ad;
pub mod member_routes;
pub mod membership_events;
pub mod moderation;
pub mod op_log;
pub mod op_receive;
pub mod op_walk;
pub mod origin;
pub mod origin_reserve;
pub mod overflow;
pub mod own_frontier;
mod own_op;
pub mod own_record_watch;
pub mod partial;
pub mod post_cut;
pub mod quarantine;
pub mod rebuild_flight;
pub(crate) mod records;
pub mod retirement_pointer;
pub mod roles;
pub mod roster;
pub mod seen_frontiers;
pub mod segments;
pub mod successor;
pub mod successor_invites;
pub mod transfer;
pub mod unlock_barrier;
mod unlock_hold;
pub mod verify_cache;
pub mod watch_ring;

#[cfg(test)]
mod test_member;
#[cfg(test)]
mod test_world;

pub use apply::{write_checkpoint_queued, write_entry, write_entry_queued, write_invite_created};
pub use bootstrap::{
    answer_bootstrap_request, encode_refusal, request_bootstrap, BootstrapAnswer, BootstrapJoiner,
};
pub use deps::{
    CardText, CommunityDhtOpenSetup, CommunityInsert, CommunityMembership, DhtRecordInfo,
    DiscoveredMember, GovernanceRuntimeDeps, MekSnapshot, OnlineMemberSnapshot, OpLanding,
    OpOutcome, OpPublication, UserStatusKind,
};
pub use dht_hydration::{
    hydrate_one_community, open_and_track_one_community, rebuild_governance,
    republish_active_records,
};
pub use error::GovernanceRuntimeError;
pub use event::{GovernanceRuntimeEvent, JoinStageStatus};
pub use invite_secrets::{fetch_invite_secrets, publish_invite_secrets};
pub use join::{
    default_community_name, derive_join_identity, find_invite_in_entries,
    inspect_invite_in_entries, merge_presence_entry, InitialPresence, InviteGovStatus,
    JoinIdentity, JoinOnlineMember,
};
pub use join_gate::{gate, phase_expired, should_stop, JoinPhase};
pub use join_stages::{
    claim_registry_slot, collect_initial_presence_state, load_governance_snapshot, ClaimedSlot,
    GovernanceSnapshot, SlotClaimCtx,
};
pub use membership_events::{process_onboarding_answers, MembershipEventDeps};
pub use op_log::{rebuild_at, rebuild_ops, HeldOp, OpFate};
pub use origin::{create_community, create_successor_community, finish_community};
pub use origin_reserve::{
    release_reserved, reserve_community, CoCreatorAcceptance, ReservedCommunity,
};
pub use overflow::{
    partition_into_pages, read_governance_with_overflow, read_my_chain, MAX_OVERFLOW_PAGES,
    OVERFLOW_PAGE_BUDGET, PRIMARY_PAGE_BUDGET,
};
pub use segments::{
    expand_community_segment, highest_segment_full, open_new_segments, segment_descriptors,
    SegmentDescriptor, MAX_SEGMENTS,
};
