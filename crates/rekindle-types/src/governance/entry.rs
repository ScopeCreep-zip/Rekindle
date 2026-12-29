//! [`GovernanceEntry`] — the per-write governance CRDT entry enum, plus
//! its admission mode. Ops carry the ordering (`super::op`).

use serde::{Deserialize, Serialize};

use crate::id::{CategoryId, ChannelId, EventId, PseudonymKey, RoleId, ThreadId};

use super::onboarding::{GuideStep, OnboardingQuestion, WelcomeChannel};

/// A single governance entry written by a member to their SMPL subkey.
///
/// The CRDT merge engine (`rekindle-governance`) processes all entries from
/// all member subkeys, orders the ops carrying them (`super::op`, power-first), and applies
/// deterministic merge rules to produce a `GovernanceState`.
///
/// Permission enforcement is reader-side: each reader validates whether the
/// writer had permission for the entry type based on the accumulated CRDT state.
/// Invalid entries are silently excluded.
/// How a community admits new members.
///
/// Two variants, not Jami's four: `ONE_TO_ONE` is our separate DM path
/// (`rekindle-dm`), and `ADMIN_INVITES_ONLY` collapses into
/// `ApprovalRequired` because `CREATE_INVITES` already gates who may
/// issue an invite at all.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum AdmissionMode {
    /// Anyone holding a valid invite joins without review. The mode is
    /// pinned by `GenesisCert.policy` (plan E3.2 decision (b)), so it is
    /// immutable; there is no admission-policy entry.
    #[default]
    Open,
    /// A `MemberJoined` must be matched by `MemberApproved` from a
    /// holder of `KICK_MEMBERS` before honest peers count the member.
    ApprovalRequired,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum GovernanceEntry {
    /// Create a new channel. It has no record of its own: its posts ride
    /// their authors' `M`/4 outboxes under its channel tag (plan E3.3).
    ChannelCreated {
        channel_id: ChannelId,
        name: String,
        /// "text", "voice", "announcement", "forum", "stage", "media"
        channel_type: String,
        category_id: Option<CategoryId>,
        position: u32,
        /// Architecture §10.8 — text-in-voice. When set, this channel
        /// is the text companion of the named voice channel; the
        /// frontend hides it from the channel list unless the local
        /// member is currently connected to that voice channel. The
        /// channel record itself is a standard SMPL record (i.e. its
        /// privacy is client-side filtering, not cryptographic
        /// gating). `None` for normal channels.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent_voice_channel_id: Option<ChannelId>,
    },

    /// Archive (soft-delete) a channel. CRDT: removes from active set.
    ChannelArchived { channel_id: ChannelId },

    /// Update channel metadata. CRDT: LWW per field per channel_id.
    ///
    /// `category_id`: `None` = no change, `Some(None)` = remove from category,
    /// `Some(Some(id))` = move to category.
    ChannelUpdated {
        channel_id: ChannelId,
        name: Option<String>,
        topic: Option<String>,
        forum_tags: Option<Vec<String>>,
        position: Option<u32>,
        slowmode_seconds: Option<u32>,
        nsfw: Option<bool>,
        /// Three states, not two: `None` leaves the category alone,
        /// `Some(None)` clears it, `Some(Some(id))` moves the channel.
        /// The same shape `ExclusionGroupEdit` models as an enum — which
        /// is what this should become, but the field is a Cap'n Proto
        /// union arm, so changing its type is a schema migration rather
        /// than a refactor.
        #[allow(
            clippy::option_option,
            reason = "unchanged / clear / set, encoded in a Cap'n Proto union arm; converging on an ExclusionGroupEdit-style enum is a schema change"
        )]
        category_id: Option<Option<CategoryId>>,
    },

    /// Define or redefine a role. CRDT: LWW per role_id (highest lamport wins).
    RoleDefinition {
        role_id: RoleId,
        name: String,
        /// 64-bit permission bitmask (see `permissions` module)
        permissions: u64,
        /// Architecture §9.3 line 1946 — higher position = higher rank
        /// (Discord convention). Used for moderation hierarchy: a member
        /// can only ban/timeout/manage another member whose max role
        /// position is strictly less than the actor's own max position.
        position: u32,
        color: u32,
        hoist: bool,
        mentionable: bool,
        self_assignable: bool,
        /// Architecture §19.4 — when set, only one role per group may
        /// be active per member. Assigning a role in this group
        /// auto-unassigns peers in the same group with a lower
        /// Lamport. Ignored when `None`. Conventionally a short slug
        /// like `"pronouns"` or `"region"`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        exclusion_group: Option<String>,
    },

    /// Assign a role to a member. CRDT: LWW-Flag per (target, role_id).
    RoleAssignment {
        target: PseudonymKey,
        role_id: RoleId,
    },

    /// Remove a role from a member. CRDT: LWW-Flag per (target, role_id).
    RoleUnassignment {
        target: PseudonymKey,
        role_id: RoleId,
    },

    /// Ban a member. CRDT: LWW-Flag per target (UnbanEntry reverses).
    ///
    /// `target_seq_frontier` is the number of `target`'s ops in the ban's
    /// causal past (its highest seq there plus one; 0 when none): every op
    /// of `target` at a seq at or above it is masked, whatever deps it
    /// cites (plan E3.2 S7c.3a, strong removal per author).
    BanEntry {
        target: PseudonymKey,
        reason: Option<String>,
        target_seq_frontier: u64,
    },

    /// Unban a member. Must have higher lamport than the corresponding BanEntry.
    UnbanEntry { target: PseudonymKey },

    /// A member joining: self-authored, op #0 of its own member record
    /// (plan E3.2, absorbs the old `JoinRequested`). `invite_proof` is
    /// `None` only for the `GenesisCert` creator. Under
    /// `AdmissionMode::ApprovalRequired` the joiner is pending until a
    /// `MemberApproved`.
    MemberJoined {
        /// DHT key of the joiner's DFLT(8) member record.
        member_record: String,
        /// The member record's owner public key, as `owner_of` names it
        /// (`VLD0:<base64url>` text).
        member_record_owner: String,
        invite_proof: Option<super::op::InviteProof>,
        /// `K_M`'s Ed25519 proof that it binds `member_record` to the
        /// author (`MEMBER_RECORD_BINDING ‖ anchor ‖ author ‖
        /// member_record`, `rekindle_secrets::member_record`); 64 bytes.
        owner_proof: Vec<u8>,
        /// The joiner's first device key, endorsed by the author (ADR 0022,
        /// plan E3.2 S7d-keys.1); `None` until S7d-keys.6 mints one at join.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        first_device: Option<super::device::DeviceEndorsement>,
    },

    /// The author moved to a new member record (self-authored).
    MemberRecordMoved {
        member_record: String,
        member_record_owner: String,
        /// The new record owner's binding proof, as in `MemberJoined`.
        owner_proof: Vec<u8>,
    },

    /// The author left the community (self-authored).
    ///
    /// `heads` records, per channel record, the seq of the author's own
    /// slot value as it held it when it left, signed by the author, the
    /// one holder of the slot's keys: a departed author's post read from
    /// history is kept only from a value at or below it, so a leaver
    /// whose slot stays writable (a restored backup) cannot back-date a
    /// post into members' history (A/B finding R3-8, as `MemberRemoved`).
    MemberLeft { heads: Vec<SlotHead> },

    /// A durable kick: removes `target` from the roster and drives MEK
    /// rotation (E3.5). Requires `KICK_MEMBERS` and outranking the target.
    ///
    /// `heads` records, per channel record, the seq of the target's slot
    /// value as the remover held it: a departed author's post read from
    /// history is kept only from a value at or below it, so a removed
    /// member writing its still-writable slot cannot back-date a post into
    /// members' history (A/B finding R3-8; Matrix judges history at the
    /// event's causal position, not by its author-asserted time).
    MemberRemoved {
        target: PseudonymKey,
        reason: Option<String>,
        #[serde(default)]
        heads: Vec<SlotHead>,
        /// The number of `target`'s ops in the removal's causal past, as
        /// on `BanEntry` (plan E3.2 S7c.3a).
        target_seq_frontier: u64,
    },

    /// Admit a pending member. Requires `KICK_MEMBERS`.
    ///
    /// Records a decision; it does not grant access. Under SMPL every
    /// slot-seed holder can write to their own subkey regardless, so
    /// admission is enforced the way every other rule here is — each
    /// reader validates and honest peers do not count an unapproved
    /// member. Same mechanism as Jami, where a join commit missing its
    /// `/invited` precondition is rejected by every peer.
    /// CRDT: LWW-Flag per target.
    MemberApproved { target: PseudonymKey },

    /// Refuse a pending member. Requires `KICK_MEMBERS`.
    /// CRDT: LWW-Flag per target, paired with `MemberApproved`.
    MemberRejected {
        target: PseudonymKey,
        reason: Option<String>,
    },

    /// Timeout a member temporarily. Strips all permissions except view.
    TimeoutEntry {
        target: PseudonymKey,
        duration_seconds: u64,
        reason: Option<String>,
        started_at: u64,
    },

    /// Remove an active timeout from a member.
    RemoveTimeoutEntry { target: PseudonymKey },

    /// Update community metadata. CRDT: LWW (highest lamport replaces all).
    CommunityMeta {
        name: Option<String>,
        description: Option<String>,
        icon_hash: Option<String>,
        banner_hash: Option<String>,
    },

    /// Community-wide default notification level (architecture §17.1
    /// three-tier cascade tier 1). The most-specific setting wins:
    /// per-channel local override > community default > implicit "all".
    /// `level` is one of "all" | "mentions" | "nothing". CRDT: LWW.
    CommunityNotificationDefault { level: String },

    /// Bump MEK generation. CRDT: Max-Register (highest generation wins).
    /// Written by the deterministic rotator after peer-to-peer MEK distribution.
    ///
    /// Readers validate that the writer is the correct deterministic rotator
    /// (or cascade successor) for the departure event specified by `trigger_departed`.
    MEKGenerationBump {
        generation: u64,
        /// The pseudonym of the departed member whose leaving triggered this rotation.
        /// Used by readers to independently verify the writer is the correct rotator.
        trigger_departed: PseudonymKey,
        /// For cascading fallback: rotator candidates that timed out before this writer
        /// took over. Readers verify each was offline (no heartbeat in 30s window).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        cascade_skipped: Vec<PseudonymKey>,
    },

    /// Create a category (display-only channel grouping).
    CategoryCreated {
        category_id: CategoryId,
        name: String,
        position: u32,
    },

    /// Archive a category.
    CategoryArchived { category_id: CategoryId },

    /// Set per-channel permission overwrite. CRDT: LWW per (channel_id, target_id).
    PermissionOverwrite {
        channel_id: ChannelId,
        /// "role" or "member"
        target_type: String,
        /// Role ID hex or member pseudonym hex
        target_id: String,
        allow: u64,
        deny: u64,
    },

    /// Create a thread. Its replies ride their authors' channel outboxes
    /// under the thread's derived tag (plan E3.3, T1).
    ThreadCreated {
        thread_id: ThreadId,
        parent_channel_id: ChannelId,
        /// The title its creator gave it, if any.
        name: Option<String>,
        starter: ThreadStarter,
        /// "public" | "private" | "announcement" | "forum_post"
        thread_type: String,
        /// Explicit invitees for private threads.
        invited: Vec<PseudonymKey>,
        /// Tag selected from the parent forum channel, when applicable.
        forum_tag: Option<String>,
        /// Auto-archive after this many seconds of inactivity.
        auto_archive_seconds: u64,
    },

    /// Archive a thread. CRDT: tombstone (archived threads excluded from merged state).
    ThreadArchived { thread_id: ThreadId },

    /// Reopen an archived thread. CRDT: LWW against `ThreadArchived` by
    /// lamport, so the later of the two decides.
    ThreadUnarchived { thread_id: ThreadId },

    /// Create or update a scheduled event (architecture §21).
    /// RSVPs are their own member-authored [`Self::EventRsvp`] entries.
    /// CRDT: LWW per `event_id` — bumping `lamport` re-publishes any field
    /// (e.g. status: Scheduled → Active → Completed).
    EventCreated {
        event_id: EventId,
        name: String,
        description: Option<String>,
        start_time: u64,
        end_time: Option<u64>,
        channel_id: Option<ChannelId>,
        /// Spec §21 line 2624 — peer-cached cover image
        /// (`ContentRef.blake3_hash` style, encoded as a hex string).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cover_image_ref: Option<String>,
        /// Spec §21 line 2625 — author for display + permission audit.
        /// Optional for backward compatibility with rows written before
        /// this field existed; readers fall back to the SMPL author
        /// pseudonym if `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        creator_pseudonym: Option<PseudonymKey>,
        /// Spec §21 line 2628 — recurrence rule.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        recurrence: Option<crate::event::RecurrenceRule>,
        /// Spec §21 line 2629 — voice-channel / stage / external /
        /// in-game. Defaults to whatever `channel_id` referenced (or
        /// `External("")` if none) for legacy rows.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        location: Option<crate::event::EventLocation>,
        /// Spec §21 line 2630 — Scheduled / Active / Completed /
        /// Cancelled. `None` decoded from legacy rows = Scheduled.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        status: Option<crate::event::EventStatus>,
    },

    /// Add a custom expression asset. CRDT: OR-Set on expression_id.
    ExpressionAdded {
        expression_id: [u8; 16],
        name: String,
        /// "emoji" | "sticker" | "soundboard"
        kind: String,
        content_hash: String,
        /// Architecture §18.4 — Lost Cargo manifest. Receivers fetch the
        /// asset bytes via the existing `RequestAttachment` /
        /// `AttachmentChunk` flow. `None` only for Removed-tombstone
        /// echoes and the rare in-tree fixture; new uploads always set
        /// this. Replaces the legacy `inline_data` path which could not
        /// fit in Veilid's 32 KiB subkey limit.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        attachment: Option<crate::attachment::AttachmentOffer>,
        animated: bool,
        tags: Vec<String>,
        /// Architecture §18.3 — soundboard-specific metadata (duration,
        /// volume, optional emoji). `None` for emoji/sticker entries
        /// and for legacy soundboard entries written before the field
        /// existed; legacy entries default to `volume: 1.0` at read.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sound_meta: Option<crate::expression::SoundboardMeta>,
        /// Architecture §18.1 line 2455 — author of the asset. Used by
        /// the audit log and the "uploaded by" display in the picker.
        /// `None` for legacy entries written before this field existed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        creator_pseudonym: Option<PseudonymKey>,
        /// Architecture §18.1 line 2456 — wall-clock seconds at upload.
        /// `None` for legacy entries; readers fall back to the entry's
        /// own Lamport for ordering displays.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        created_at: Option<u64>,
        /// Architecture §18.1 line 2459 — when `Some(false)` peers
        /// outside this community must not see the asset (gates the
        /// `USE_EXTERNAL_EMOJIS` cross-community path). `None` and
        /// `Some(true)` mean shareable; readers treat `None` as `true`
        /// because the previous behaviour was effectively shareable.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        available_to_peers: Option<bool>,
    },

    /// Remove a custom expression. CRDT: OR-Set tombstone by expression_id.
    ExpressionRemoved { expression_id: [u8; 16] },

    /// Archive a scheduled event. CRDT: tombstone.
    EventArchived { event_id: EventId },

    /// The author's RSVP to a live event (plan C7.15). Member-authored,
    /// like Matrix's `m.calendar.rsvp` relation (MSC4496); readers
    /// aggregate them per event. CRDT: LWW per (`event_id`, author).
    EventRsvp {
        event_id: EventId,
        status: crate::event::RsvpStatus,
    },

    /// A report to the moderators (plan E3.1, D26): an automod
    /// `alert_moderators` match or a member's report. Any member may write
    /// one; readers holding `MANAGE_MESSAGES` see the queue. CRDT: G-Set
    /// per `report_id`, the lowest `(lamport, author)` kept on a collision.
    ModReport {
        report_id: [u8; 16],
        target: super::ModReportTarget,
        reason: String,
    },

    /// Onboarding configuration. CRDT: LWW (latest lamport wins).
    OnboardingConfig {
        enabled: bool,
        /// "default", "guided", "gated"
        mode: String,
        default_channels: Vec<ChannelId>,
        questions: Vec<OnboardingQuestion>,
        welcome_message: Option<String>,
        guide_steps: Vec<GuideStep>,
    },

    /// Welcome screen shown after onboarding. CRDT: LWW (latest lamport wins).
    WelcomeScreen {
        description: String,
        channels: Vec<WelcomeChannel>,
    },

    /// Admin delete a message (tombstone). Requires MANAGE_MESSAGES in the
    /// channel and a role no lower than the post's author's (plan E3.3 M1),
    /// so the op names the author: the validator judges the rank at the
    /// op's causal position, and readers apply the delete only to a post
    /// by that author.
    AdminDelete {
        message_id: [u8; 16],
        channel_id: ChannelId,
        /// The removed post's author.
        author: PseudonymKey,
        reason: Option<String>,
    },

    /// Plate Gate (architecture §15) — adds a new registry + governance
    /// segment when the highest existing segment has its 255 slots filled.
    /// Admin-only (`MANAGE_COMMUNITY`) per §15.2; merged as ORMap-of-CRDTs
    /// per Shapiro 2011 / Almeida et al. 2016 (arXiv:1603.01529).
    ///
    /// Wire-format note: §4.6 of the architecture spec writes this with
    /// `segment_index: u16, slot_range: (u16, u16), keys: TypedKey`. The
    /// in-tree shape uses `u32` and `String` for forward compatibility
    /// (Veilid `TypedKey` round-trips through `String` everywhere else in
    /// the codebase; widening `u16→u32` costs nothing and avoids cascade
    /// edits across merge.rs / validate.rs / audit.rs / proptests).
    /// Functionally identical.
    ///
    /// Slot indices are GLOBAL across segments (architecture §15.2:2271
    /// "slots 255–509"). A member's `subkey_index` in segment N's record
    /// is the LOCAL index `0..255`; their global slot is
    /// `slot_range_start + local_subkey`. Slot keypair derivation
    /// (§8.3:1659-1676) takes the global index, so per-segment uniqueness
    /// is automatic — no `segment_index` parameter is needed in the HKDF
    /// input.
    SegmentAdded {
        segment_index: u32,
        registry_key: String,
        anchor: String,
        slot_range_start: u32,
        slot_range_end: u32,
    },

    /// AutoMod rule. CRDT: LWW per rule_id.
    AutoModRule {
        rule_id: [u8; 16],
        name: String,
        enabled: bool,
        /// JSON-encoded trigger config (keyword list, regex patterns)
        trigger_json: String,
        action: super::AutoModAction,
    },

    /// Remove a role definition. CRDT: tombstone (archived roles excluded from merged state).
    RoleArchived { role_id: RoleId },

    /// Update category metadata. CRDT: LWW per category_id.
    CategoryUpdated {
        category_id: CategoryId,
        name: Option<String>,
        position: Option<u32>,
    },

    /// Create an invite. In v2.0, invites are governance entries rather than
    /// manifest subkeys. The several-KB encrypted `InviteSecrets` blob lives
    /// in its own single-owner DFLT record (see
    /// `rekindle_governance_runtime::invite_secrets`); governance stores only
    /// the pointer so the entry stays within the SMPL per-subkey size cap.
    InviteCreated {
        invite_id: [u8; 16],
        /// The invite's public id and join-proof key (hex Ed25519 public key
        /// seeded by BLAKE3 `derive_key` under `domains::INVITE_JOIN` over
        /// the code, plan E3.2 S10). The raw code is never stored.
        code_hash: String,
        max_uses: u32,
        expires_at: Option<u64>,
        /// DHT record key of the DFLT record holding the encrypted
        /// `InviteSecrets` blob (decrypted with the out-of-band invite code).
        secrets_record_key: String,
    },

    /// Revoke an invite. CRDT: tombstone by invite_id.
    InviteRevoked { invite_id: [u8; 16] },

    /// Lost Cargo: admin pin/unpin of an attachment. Pinned files are
    /// exempt from local LRU cache eviction (architecture §28.9 line 3283).
    /// Requires `MANAGE_COMMUNITY`. CRDT: LWW per `attachment_id` —
    /// later lamport wins; merged state is the boolean `pinned` flag.
    AttachmentPinned {
        attachment_id: [u8; 16],
        /// True = pinned, false = unpinned.
        pinned: bool,
    },

    /// Architecture §10.7 + §20.6 — community-wide policy text plus
    /// raid-protection thresholds. Notification defaults live in the
    /// separate `CommunityNotificationDefault` entry (architecture §17.1).
    /// Peer-side rate detection alerts moderators when join volume
    /// exceeds `max_joins_per_interval` within `join_interval_seconds`.
    /// Requires `MANAGE_COMMUNITY`. CRDT: LWW community-wide.
    CommunityPolicy {
        /// Optional policy / rules markdown shown to new members
        /// (architecture §10.7 line 724).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        policy_text: Option<String>,
        /// Architecture §20.6 default: 20 joins per 10 minutes.
        max_joins_per_interval: u32,
        /// Window length for the rate detector. Default 600 s.
        join_interval_seconds: u32,
    },

    /// A governance checkpoint (plan E3.2 S7c.3): an acceleration hint
    /// over a causal cut, endorsed by the op's author. It changes no state.
    Checkpoint(super::checkpoint::Checkpoint),

    /// A successor community, a transfer offer or its acceptance (ADR 0011,
    /// plan E3.2 S7s.3e): creator-signed, an acceptance by the offer's
    /// `transferTo` only.
    CommunitySuccessor(super::successor::CommunitySuccessor),

    /// The author pseudonym endorses one of its device keys (ADR 0022, plan
    /// E3.2 S7d-keys.1): valid from any carrier.
    DeviceKey(super::device::DeviceEndorsement),

    /// The author pseudonym retires one of its device keys above a seq
    /// (ADR 0022 rules 4 and 5): valid from any carrier.
    DeviceRetired(super::device::DeviceRetired),

    /// A co-signed re-admission of a member's new device key after a fork
    /// (ADR 0022 rules 7 and 8).
    DeviceReadmit(super::device::DeviceReadmit),

    /// A transfer recipient's link request to the offer's other creators
    /// (lead decision (46)); by the offer's `transferTo` only.
    SuccessorLinkRequest(super::successor::SuccessorLinkRequest),

    /// A co-creator's creator link answering a request naming it (lead
    /// decision (46)).
    SuccessorLink(super::successor::SuccessorLink),

    /// A device's re-enrolment after a restore or a clone signal (ADR 0022
    /// rules 4 and 7, plan E3.2 S7d-keys.10): the retirement of its copied
    /// key and the endorsement of its new one, signed by the new key at
    /// its seq 0.
    DeviceReEnrol(super::device::DeviceReEnrol),
}

/// The message a thread is about. A message id is its author's own, so both
/// name it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ThreadStarter {
    pub author: PseudonymKey,
    pub message_id: String,
}

/// The exact value of a member's slot in one channel record, as a
/// `MemberRemoved` or the member's own `MemberLeft` records it (A/B
/// finding R3-8, plan S9): its seq and the digest of its decrypted page
/// (`rekindle_secrets::slot_head_digest`). A reader keeps the departed
/// member's backfilled posts only when read from exactly this value.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SlotHead {
    pub record_key: String,
    pub seq: u32,
    pub digest: [u8; 32],
}
