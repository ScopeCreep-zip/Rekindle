//! Deps trait surface for Phase 19 channel-messaging ops (REDO).
//!
//! One composite trait (`ChannelMessagingDeps`) abstracts every
//! src-tauri/Veilid/SQLite/Stronghold capability the crate's pure
//! pipeline logic needs. The Host's
//! `HostChannel` (`rekindle_node::host::adapters::channel`) implements it.
//!
//! Schwarzschild boundary: all Veilid types are exchanged as opaque
//! `String`/`Vec<u8>` here. The crate never imports `veilid-core`.
//!
//! Matches the Phase 17 `MekDistributeDeps` + Phase 18 `GovernanceRuntimeDeps`
//! pattern — single composite trait with sync state reads + async
//! DHT/I/O methods.

use std::collections::HashMap;

use async_trait::async_trait;
use rekindle_codec::community::channel_record::ChannelRecordEntry;
use rekindle_codec::community::envelope::CommunityEnvelope;
use rekindle_governance::state::{GovernanceState, ThreadState};
use rekindle_records::lease::{CommunityLeases, LeaseId};
use rekindle_secrets::ed25519_dalek::SigningKey;
use rekindle_types::draft::SentDraft;
use rekindle_types::epoch::StreamPlace;
use rekindle_types::governance::GovernanceEntry;
use rekindle_types::hybrid_time::HybridTime;
use rekindle_types::id::PseudonymKey;
use rekindle_types::own_post::OwnPost;
use rekindle_types::thread::ThreadReplyRef;

use crate::error::ChannelError;

// ---------- DTOs ----------

/// Channel-level config snapshot needed by the send pipeline
/// (slowmode + max body size + mention rules).
#[derive(Debug, Clone)]
pub struct ChannelInfoSnapshot {
    pub channel_id: String,
    pub channel_type: String,
    pub slowmode_seconds: Option<u32>,
    pub last_send_at_ms: Option<i64>,
    pub is_forum: bool,
}

/// Pseudonym + signing key for the local user in a community.
pub struct PseudonymCredentials {
    pub pseudonym: PseudonymKey,
    pub signing_key: SigningKey,
}

/// One row from the `messages` SQLite table: a body to forward, or the
/// message a thread is about.
#[derive(Debug, Clone)]
pub struct ChannelMessageRow {
    pub sender_key: String,
    pub body: String,
    /// An automod rule hides its body here until it is revealed.
    pub automod_blurred: bool,
    /// The message id of the stored parent this row replies to.
    pub reply_to: Option<String>,
}

/// One entry of a channel's (or thread's) outbox stream (plan E3.3), read
/// from its author's channel outbox (`M`/4), verified under the author at
/// its chain seq and linked to the stream by its tag.
#[derive(Debug, Clone)]
pub struct OutboxItem {
    pub admission: Option<rekindle_types::dto::channel_message::PostAdmission>,
    pub author: rekindle_types::id::PseudonymKey,
    /// Its place in its author's stream, frozen at creation: an author's ops
    /// are ordered by it (rules E1, R1).
    pub stream_place: StreamPlace,
    /// When the author wrote it (signed with the entry): its place among
    /// other authors' entries.
    pub time: HybridTime,
    pub entry: ChannelRecordEntry,
}

/// Our durable local echo of a reply still waiting to be sent.
#[derive(Debug, Clone)]
pub struct PendingThreadReply {
    pub message_id: String,
    pub body: String,
    pub time: HybridTime,
    pub stream_place: StreamPlace,
    pub send_state: rekindle_types::message::SendState,
}

/// Member-profile lookup result — display name + role ids the local
/// user holds. Used by mention-resolution + notification routing.
#[derive(Debug, Clone, Default)]
pub struct MemberMentionView {
    pub display_name: Option<String>,
    pub role_ids: Vec<rekindle_types::id::RoleId>,
}

/// Role definition view used by mention validation — roles list +
/// mentionable flag per role.
#[derive(Debug, Clone)]
pub struct RoleSnapshot {
    pub id: rekindle_types::id::RoleId,
    pub name: String,
    pub mentionable: bool,
}

/// View of a community expression (custom emoji / sticker / soundboard
/// sound) — mirrors src-tauri's `ExpressionInfo` shape. Expressions
/// persist via `GovernanceEntry::ExpressionAdded`; the inline blob
/// bytes are loaded from the Files cache by the adapter.
#[derive(Debug, Clone)]
pub struct ExpressionView {
    pub expression_id: String,
    pub name: String,
    pub kind: String,
    pub content_hash: String,
    /// `data:` URL of the cached bytes, for a media type on the kind's
    /// allowlist (PNG/WebP/GIF images; Ogg/WebM/MP3 soundboard clips).
    pub inline_data_url: Option<String>,
    pub media_type: Option<String>,
    pub animated: bool,
    pub tags: Vec<String>,
    pub sound_meta: Option<rekindle_types::expression::SoundboardMeta>,
    pub creator_pseudonym: Option<String>,
    pub created_at: Option<u64>,
    pub available_to_peers: bool,
}

/// A sent post: the payload of its outbox `channel_post` row.
pub use rekindle_types::message::ChannelPost;

/// Sent-message echo for the local "you said this" UI event.
#[derive(Debug, Clone)]
pub struct SentChannelMessageEcho {
    pub community_id: String,
    pub message_id: String,
    pub sender_pseudonym: String,
    pub time: HybridTime,
    /// Its place in our stream.
    pub stream_place: StreamPlace,
    pub body: String,
    pub channel_id: String,
    /// The message id of the message this one replies to, when it does.
    pub reply_to: Option<String>,
    /// The thread reply this post shows in its channel, when it does.
    pub broadcast_of: Option<ThreadReplyRef>,
    /// The original author's pseudonym when this is a forward.
    pub forwarded_from_author: Option<String>,
}

// ---------- Trait ----------

#[async_trait]
pub trait ChannelMessagingDeps: Send + Sync {
    // ---------- The node's time authority ----------

    /// The time of something written now in `community_id`: after everything
    /// seen there. Given out once, to be stored and signed with it.
    fn stamp(&self, community_id: &str) -> HybridTime;

    /// The wall time in seconds, for deadlines and ages. It orders nothing.
    fn now_secs(&self) -> u64;

    // ---------- Identity / credentials ----------

    fn identity_secret(&self) -> Option<[u8; 32]>;
    fn owner_key(&self) -> Option<String>;
    fn my_pseudonym_hex(&self, community_id: &str) -> Option<String>;
    fn my_role_ids(&self, community_id: &str) -> Vec<rekindle_types::id::RoleId>;
    fn pseudonym_credentials(
        &self,
        community_id: &str,
    ) -> Result<PseudonymCredentials, ChannelError>;

    // ---------- Community / channel state (read) ----------

    fn channel_info(&self, community_id: &str, channel_id: &str) -> Option<ChannelInfoSnapshot>;

    /// Community and channel keys (plan D6). Channel text, threads and
    /// attachments are under `scope_for_text`.
    fn keys(&self) -> std::sync::Arc<dyn rekindle_types::channel_keys::ChannelKeyProvider>;

    fn governance_state(&self, community_id: &str) -> Option<GovernanceState>;

    /// Look up the cached compiled-automod-rules for a community. The
    /// adapter holds the cache (regex JIT state is expensive); the
    /// crate-side `compiled_rules` rebuilds on fingerprint mismatch.
    fn automod_compiled_cache_get(
        &self,
        community_id: &str,
    ) -> Option<std::sync::Arc<crate::automod::AutoModCompiledCache>>;

    fn automod_compiled_cache_set(
        &self,
        community_id: &str,
        cache: std::sync::Arc<crate::automod::AutoModCompiledCache>,
    );
    /// One thread of [`governance_state`](Self::governance_state).
    fn thread_state(&self, community_id: &str, thread_id: &str) -> Option<ThreadState>;

    fn member_profile(&self, community_id: &str, pseudonym_hex: &str) -> MemberMentionView;

    /// All known member profiles for a community, keyed by pseudonym
    /// hex. Used by mention resolve_to_wire to map display names back
    /// to pseudonyms.
    fn list_member_profiles(&self, community_id: &str) -> HashMap<String, MemberMentionView>;
    fn community_roles(&self, community_id: &str) -> Vec<RoleSnapshot>;
    fn compute_my_permissions(&self, community_id: &str) -> u64;

    // ---------- DHT ----------

    /// End a borrow of the host's record pool.
    async fn release_record(&self, lease: LeaseId);

    /// Every entry of the stream `stream_id` (a channel of `community_id`)
    /// across its authors' channel outboxes, author by author in chain
    /// order (plan E3.3). An outbox not readable now is skipped.
    async fn read_outbox_entries(&self, community_id: &str, stream_id: &str) -> Vec<OutboxItem>;

    /// Hand records the community keeps for its session to the host,
    /// which holds and watches them (the governance runtime's hook of the
    /// same name; plan C7.5).
    async fn community_records_ready(&self, community_id: &str, leases: CommunityLeases);

    // ---------- The outbox's channel_post stream (plan E2.5) ----------

    /// Our queued or awaiting-key replies of one thread, including its starter.
    async fn pending_thread_replies(
        &self,
        community_id: &str,
        thread_id: &str,
    ) -> Result<Vec<PendingThreadReply>, ChannelError>;

    /// Store `posts`, each with the message it shows here, at the end of
    /// their streams, and empty the draft they were typed as: all of it or
    /// nothing. The one way an entry of ours is made; from then on only the
    /// outbox moves its state. A post that shows a message counts for its
    /// channel's slowmode. Returns each one's place in our stream.
    ///
    /// # Errors
    /// The draft is not what is being sent any more, or the store failed.
    /// Nothing was stored.
    async fn commit_posts(
        &self,
        posts: Vec<OwnPost>,
        draft: Option<SentDraft>,
    ) -> Result<Vec<StreamPlace>, ChannelError>;

    /// [`Self::commit_posts`] for one entry about another message.
    ///
    /// # Errors
    /// The store failed.
    async fn commit_entry(&self, post: ChannelPost) -> Result<StreamPlace, ChannelError> {
        let places = self.commit_posts(vec![OwnPost::entry(post)], None).await?;
        (places.into_iter().next())
            .ok_or_else(|| ChannelError::Adapter("a stored entry has no place".into()))
    }

    /// `message`'s write could not be made: its row settles `failed`.
    async fn fail_post(&self, message: &str);

    /// `community_id`'s posts waiting for their channel's key, each
    /// channel's first-composed first.
    async fn waiting_posts(&self, community_id: &str) -> Vec<ChannelPost>;

    /// Release the waiting post `message` to its write (`queued`). `false`
    /// when it was not waiting: another release took it.
    async fn release_waiting_post(&self, message: &str) -> bool;

    // ---------- DB (channel messages) ----------

    async fn find_channel_message_by_id(
        &self,
        channel_id: &str,
        message_id: &str,
    ) -> Option<ChannelMessageRow>;

    // ---------- DB (threads) ----------

    /// A merged thread's creation time from the signed governance op.
    async fn thread_created_at(
        &self,
        community_id: &str,
        op: &rekindle_types::governance::OpHash,
    ) -> Result<u64, ChannelError>;

    // ---------- Expressions (Files cache + governance state) ----------

    /// Upload an expression blob into the community's Lost Cargo cache,
    /// returning the AttachmentOffer the GovernanceEntry::ExpressionAdded
    /// references.
    fn upload_expression_to_cache(
        &self,
        community_id: &str,
        expression_id: [u8; 16],
        bytes: &[u8],
        filename: String,
        mime_type: String,
    ) -> Result<rekindle_types::attachment::AttachmentOffer, ChannelError>;

    /// Read the cached expression bytes via its `AttachmentOffer`.
    /// Returns `None` when the asset hasn't been pulled into the local
    /// cache yet (eager fetch happens on governance merge).
    fn read_expression_bytes(
        &self,
        community_id: &str,
        offer: &rekindle_types::attachment::AttachmentOffer,
    ) -> Option<Vec<u8>>;

    // ---------- Mesh ----------

    fn send_to_mesh(
        &self,
        community_id: &str,
        envelope: &CommunityEnvelope,
    ) -> Result<(), ChannelError>;

    // ---------- Governance ----------

    /// Apply a governance entry by delegating to
    /// `rekindle_governance_runtime::apply::write_entry` through the
    /// src-tauri governance_adapter. Returns once the entry is signed,
    /// written to DHT, gossiped, and merged into the in-memory snapshot.
    async fn write_governance_entry(
        &self,
        community_id: &str,
        entry: GovernanceEntry,
    ) -> Result<(), ChannelError>;

    // ---------- Permissions ----------

    fn require_channel_permission(
        &self,
        community_id: &str,
        channel_id: Option<&str>,
        perm_bits: u64,
    ) -> Result<(), ChannelError>;

    // ---------- Events ----------

    fn emit_chat_event_local(&self, echo: &SentChannelMessageEcho);
    /// Our post `message_id` moved to `state`: waiting for its key, released
    /// to its write (plan E3.2 S7l), sent or failed.
    fn emit_send_state(
        &self,
        community_id: &str,
        channel_id: &str,
        message_id: &str,
        state: rekindle_types::message::SendState,
    );
}
