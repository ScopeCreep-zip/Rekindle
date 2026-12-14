//! Community membership lifecycle events.
//!
//! Covers every state transition a member can undergo: join request,
//! approval, rejection, join announcement, leave, kick, ban, unban,
//! timeout, role change, and onboarding completion.

use serde::{Deserialize, Serialize};

/// Membership lifecycle events.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum MembershipEvent {
    /// A joiner waits for approval under `ApprovalRequired`.
    /// Triggered by: the Host, when the merged governance first lists the
    /// joiner's signed `MemberJoined` as pending (`member_events.rs`).
    JoinRequested {
        community: String,
        pseudonym: String,
        display_name: String,
        has_invite: bool,
    },
    /// The full member list was re-read and should be re-rendered.
    ///
    /// Not a membership *change*: a refresh follows a registry scan or
    /// a governance rebuild, where the delta is unknown and the
    /// frontend re-queries rather than patching rows.
    MembersRefreshed { community: String },

    /// A member was found by scanning the registry, rather than
    /// announced by gossip.
    ///
    /// Distinct from [`Self::Joined`]: discovery says "this slot is
    /// occupied and always was", so a frontend adds the row without
    /// the join chrome (system message, sound, join toast).
    MemberDiscovered {
        community: String,
        pseudonym: String,
        display_name: String,
        /// Which registry slot they occupy.
        subkey_index: u32,
    },

    /// Per-phase progress through the self-sovereign join.
    ///
    /// Architecture §6.2: emitted before and after each gated phase
    /// (governance snapshot → invite decode → slot claim → presence →
    /// open records → watch) so a frontend renders a stepper instead of
    /// one long spinner. A CLI prints the same phases as lines.
    JoinProgress {
        community: String,
        /// The phase name.
        stage: String,
        /// `started` | `done` | `failed` | `timedOut`.
        status: String,
    },

    /// A new member joined the community (everyone sees this).
    /// Triggered by: the Host, when the merged governance first lists the
    /// member (`member_events.rs`); the gossip notice publishes none.
    Joined {
        community: String,
        pseudonym: String,
        /// The name on the member's verified card (`M`/0), when we have
        /// read it; `None` = not read yet, never "" (plan E3.2 F9-2). The
        /// event goes out at once, so the name usually follows as a
        /// [`Self::MemberCardChanged`]; a frontend shows the short
        /// pseudonym until then.
        display_name: Option<String>,
        role_ids: Vec<String>,
    },
    /// We joined `community` (plan E3.2): the one event of our own join,
    /// whichever path it took (a link, or a co-creator's `CreatorJoin`);
    /// [`Self::Joined`] names any member, us included, once the merged
    /// governance lists them.
    /// Triggered by: the Host's join, once the community is installed.
    SelfJoined { community: String, name: String },
    /// Our join of `community` was withdrawn after it returned: the
    /// inviter answered a retried bootstrap exchange and refused our
    /// `MemberJoined` (plan E3.1/JN1, ADR 0019's outcome rule), so the Host
    /// left and forgot the community. A refusal at once is the join call's
    /// error instead; this is the only word of a deferred one.
    /// Triggered by: the Host's `withdraw_refused_join`, once, when the
    /// withdrawal drops the community's store entry (`create_leave.rs`
    /// `drop_community_entry`), in place of `Forgotten`; never for a
    /// refusal of a join a later re-join superseded. Kept as session state
    /// (the journal's keyed standing events, `host::join_withdrawal`) until
    /// the community's window closes, we join it again, or the identity
    /// locks: a window that opens or subscribes after the withdrawal is
    /// handed it in its standing snapshot.
    JoinWithdrawn {
        community: String,
        /// The community's name as the Host held it when it forgot the
        /// community: a window that never read the community's row still
        /// lists it, in place, beside the withdrawal.
        name: String,
        /// The inviter's typed refusal.
        reason: crate::join_refusal::JoinRefusal,
        /// What the user is told, in the Host's words
        /// ([`crate::join_refusal::JoinRefusal::withdrawn_text`]).
        reason_text: String,
        /// The refused MemberJoined, whose publication verdict this replaces.
        op: String,
        /// Short reason for the closed composer in the retained window.
        posting_disabled_reason: String,
        /// The community as this user held it when the Host forgot it (its
        /// window's view and member list, read before the refusal was
        /// applied; nothing fetched after): a window that never read the
        /// community's row lays it out from this as it was. Absent when the
        /// Host held no view of it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        held: Option<Box<crate::dto::community::WithdrawnCommunity>>,
    },
    /// The name on a member's verified card (`M`/0, signed by the
    /// pseudonym, its owner pinned to the member's `MemberJoined`), on the
    /// first read of that card and on each change (plan E3.2 F9-2).
    /// Triggered by: the Host, when it notes a card name it did not hold
    /// (`CommunityStore::note_member_card`). Ours too, after we set our
    /// name or custom status (plan E3.4 S6).
    MemberCardChanged {
        community: String,
        pseudonym: String,
        /// Never empty: the card's per-community name, else the member's
        /// short pseudonym fingerprint (the Host's, never the frontend's).
        display_name: String,
        /// The card's custom status, when it says one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        custom_status: Option<String>,
    },
    /// A member left the community voluntarily.
    /// Triggered by: the Host, when the merged governance first holds the
    /// member's `MemberLeft`, on every member's frontends, the leaver's
    /// own included; the gossip notice publishes none.
    Left {
        community: String,
        pseudonym: String,
    },
    /// We no longer hold `community`: our leave (a withdrawn join publishes
    /// `JoinWithdrawn` instead), or our Forget of a community we were
    /// removed from dropped its store
    /// entry and stored membership (plan E3.2). Not a governance change:
    /// published by the Host on the one path that drops the entry
    /// (`create_leave.rs` `drop_community_entry`), device-scoped, so it
    /// reaches every frontend holding the community list after the
    /// community's own subscription state is torn down. A frontend drops
    /// the community; one it does not list is a no-op.
    Forgotten {
        community: String,
        /// A voluntary departure's terminal posting denial, in the Host's words.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        posting_disabled_reason: Option<String>,
    },
    /// A member was removed by an operator.
    /// Triggered by: the desktop's gossip `Kick` notice
    /// (`control_moderation.rs`), until the merged `MemberRemoved` is the
    /// only trigger.
    Removed {
        community: String,
        pseudonym: String,
    },
    /// A member was kicked (immediate removal, can rejoin).
    /// Triggered by: the Host, once per removal, when the merged governance
    /// first holds the `MemberRemoved` (`member_events.rs`, our own removal
    /// `own_removal.rs`); the gossip notice publishes none.
    Kicked {
        community: String,
        target_pseudonym: String,
        /// The remover's pseudonym, when the merged op names it: our own
        /// removal (plan E3.2 S9 own removal) carries it, as does another's.
        removed_by: Option<String>,
        /// The display name on the remover's verified card, when held.
        removed_by_name: Option<String>,
        /// The reason the removal op gave (A/B R5-2), shown to the removed
        /// member. Bounded at the source: governance validation refuses a
        /// removal whose reason exceeds `key_format::MAX_NOTE_LEN`, as for
        /// a mod report.
        reason: Option<String>,
        /// The composer gate, sent to the removed member.
        posting_disabled_reason: Option<String>,
    },
    /// A member was banned (permanent removal, cannot rejoin).
    /// Triggered by: the Host, once per ban, when the merged governance
    /// first holds it (`member_events.rs`, our own ban `own_removal.rs`);
    /// the gossip notice publishes none.
    Banned {
        community: String,
        target_pseudonym: String,
        /// The remover's pseudonym, when the merged op names it: our own
        /// removal (plan E3.2 S9 own removal) carries it, as does another's.
        removed_by: Option<String>,
        /// The display name on the remover's verified card, when held.
        removed_by_name: Option<String>,
        /// The reason the removal op gave (A/B R5-2), shown to the removed
        /// member. Bounded at the source: governance validation refuses a
        /// removal whose reason exceeds `key_format::MAX_NOTE_LEN`, as for
        /// a mod report.
        reason: Option<String>,
        /// The composer gate, sent to the removed member.
        posting_disabled_reason: Option<String>,
    },
    /// A member was unbanned.
    /// Triggered by: the Host, when the merged governance lifts the ban
    /// (`member_events.rs`); the gossip notice publishes none.
    Unbanned {
        community: String,
        target_pseudonym: String,
    },
    /// A member was timed out (temporary restriction).
    /// Triggered by: the Host, when the merged governance holds a new
    /// `TimeoutEntry` for the member (`member_events.rs`).
    TimedOut {
        community: String,
        target_pseudonym: String,
        duration_seconds: u64,
        reason: Option<String>,
    },
    /// A member's timeout was removed early.
    /// Triggered by: the Host, when the merged governance drops the
    /// member's timeout (`RemoveTimeoutEntry`, `member_events.rs`).
    TimeoutRemoved {
        community: String,
        target_pseudonym: String,
    },
    /// A member's timeout status changed: `timeout_until` (unix seconds)
    /// is when it ends, `None` once lifted. Published beside `TimedOut`
    /// and `TimeoutRemoved`, for the member list's state.
    /// Triggered by: the Host, from the merged governance
    /// (`member_events.rs`).
    TimeoutStatusChanged {
        community: String,
        pseudonym: String,
        timeout_until: Option<u64>,
    },
    /// A member's roles changed.
    /// Triggered by: the Host's governance runtime event
    /// (`host/adapters/governance/events.rs`).
    RolesChanged {
        community: String,
        pseudonym: String,
        role_ids: Vec<String>,
    },
    /// A member completed onboarding.
    /// Triggered by: gossip `ControlPayload::OnboardingComplete`.
    OnboardingCompleted {
        community: String,
        pseudonym: String,
        role_ids: Vec<String>,
    },
    /// Onboarding answers were submitted.
    /// Triggered by: gossip `ControlPayload::SubmitOnboardingAnswers`.
    OnboardingAnswersSubmitted {
        community: String,
        sender_pseudonym: String,
        answer_count: usize,
    },
}

#[cfg(test)]
#[path = "membership_tests.rs"]
mod tests;
