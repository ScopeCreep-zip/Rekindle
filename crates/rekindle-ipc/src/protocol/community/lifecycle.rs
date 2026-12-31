//! The communities: create, join, leave, the lists, the waiting room, ownership and invites (plan E3.1), carried as `CommunityRequest::Lifecycle`.

use rekindle_types::display::{CommunityDetail, CommunityOverview};
use rekindle_types::dto::community::{
    CommunityCreated, CommunityInviteCreated, CommunityInviteView, CommunityJoined,
    CommunityMemberView, CommunityView,
};
use rekindle_types::dto::community_acts::{
    DeviceEnrolled, DeviceReEnrolled, EntryWritten, WaitingRoom,
};

use crate::protocol::request::{domain, redacted, request};
use crate::protocol::AgentCapability;

request! {
    /// Create a new community.
    CommunityCreate {
        name: String,
        description: String,
        /// Genesis admission mode. `false` (the default) is
        /// `AdmissionMode::Open`; `true` requires an approval before
        /// honest peers count a joiner as a member.
        ///
        /// Chosen at creation and only at creation — the merge honours
        /// `AdmissionPolicy` solely as the genesis entry, so this cannot
        /// be changed later by anyone holding `MANAGE_COMMUNITY`.
        #[serde(default)]
        approval_required: bool,
        /// Friends (identity keys) named co-creators (plan E3.2 S7s.3):
        /// each is invited and the genesis lists those that accept.
        #[serde(default)]
        co_creators: Vec<String>,
    },
    "CommunityCreate", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => CommunityCreated
}

request! {
    /// Stop waiting on `identity`, a co-creator of our pending creation
    /// of `anchor` that has not answered; it is told (plan E3.2 S7s.3).
    #[derive(Debug)]
    CreatorRemove { anchor: String, identity: String },
    "CreatorRemove", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// Cancel our pending creation of `anchor`: the records are released
    /// and every co-creator is told (plan E3.2 S7s.3).
    #[derive(Debug)]
    CommunityCreateCancel { anchor: String },
    "CommunityCreateCancel", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// Answer a held co-creator invite to `anchor` (plan E3.2 S7s.3).
    #[derive(Debug)]
    CreatorInviteAnswer { anchor: String, accept: bool },
    "CreatorInviteAnswer", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// Join a community via anchor key or invite code.
    CommunityJoin {
        invite: String,
        /// The name to go by there, on our card from the start. With none,
        /// members see our short key fingerprint.
        display_name: Option<String>,
    },
    "CommunityJoin", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => CommunityJoined
}

request! {
    /// Leave a community.
    #[derive(Debug)]
    CommunityLeave { anchor: String },
    "CommunityLeave", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// Delete a community we were removed from: its kept history, keys
    /// and every local row (plan E3.2 S9 R3-5).
    #[derive(Debug)]
    CommunityForget { anchor: String },
    "CommunityForget", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// The held co-creator invites and our pending creations' co-creator
    /// states (plan E3.2 S7s.3g), read once a window's event stream is
    /// live.
    #[derive(Debug)]
    CoCreationSnapshot,
    "CoCreationSnapshot", Query, Authenticated, Some(AgentCapability::CommunitiesRead)
        => rekindle_types::dto::community_co_creation::CoCreationSnapshot
}

request! {
    /// List all joined communities.
    #[derive(Debug)]
    CommunityList,
    "CommunityList", Query, Authenticated, Some(AgentCapability::CommunitiesRead)
        => Vec<CommunityOverview>
}

request! {
    /// Every joined community as its window renders it (channels,
    /// categories, roles, our standing).
    #[derive(Debug)]
    CommunityViews,
    "CommunityViews", Query, Authenticated, Some(AgentCapability::CommunitiesRead)
        => Vec<CommunityView>
}

request! {
    /// A community's member list.
    #[derive(Debug)]
    CommunityMembers { anchor: String },
    "CommunityMembers", Query, Authenticated, Some(AgentCapability::CommunitiesRead)
        => Vec<CommunityMemberView>
}

request! {
    /// Get detailed community info (channels, roles, members).
    #[derive(Debug)]
    CommunityInfo { anchor: String },
    "CommunityInfo", Query, Authenticated, Some(AgentCapability::CommunitiesRead)
        => CommunityDetail
}

request! {
    /// Edit a community's name, description, icon or banner; `None` keeps
    /// the merged value.
    CommunityUpdateInfo {
        anchor: String,
        name: Option<String>,
        description: Option<String>,
        icon_hash: Option<String>,
        banner_hash: Option<String>,
    },
    "CommunityUpdateInfo", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// Approve a pending member from the waiting room.
    #[derive(Debug)]
    CommunityApprove {
        anchor: String,
        member_pseudonym: String,
    },
    "CommunityApprove", Write, Authenticated, Some(AgentCapability::ModerationWrite)
        => ()
}

request! {
    /// Reject a pending member from the waiting room.
    CommunityReject {
        anchor: String,
        member_pseudonym: String,
        reason: String,
    },
    "CommunityReject", Write, Authenticated, Some(AgentCapability::ModerationWrite)
        => ()
}

request! {
    /// List pending join requests for a community.
    #[derive(Debug)]
    CommunityPendingMembers { anchor: String },
    "CommunityPendingMembers", Query, Authenticated, Some(AgentCapability::CommunitiesRead)
        => WaitingRoom
}

request! {
    /// Offer `anchor` to the member `transfer_to` (pseudonym hex): a
    /// transfer, completed only by that member's acceptance (plan E3.2
    /// S7s.4, lead decisions (24)–(26)). Creator-only; our latest offer or
    /// withdrawal supersedes our earlier ones.
    #[derive(Debug)]
    CommunityOfferTransfer { anchor: String, transfer_to: String },
    "CommunityOfferTransfer", Write, Authenticated, None
        => ()
}

request! {
    /// Withdraw our standing transfer offer of `anchor` (decision (26)).
    #[derive(Debug)]
    CommunityWithdrawTransfer { anchor: String },
    "CommunityWithdrawTransfer", Write, Authenticated, None
        => ()
}

request! {
    /// Accept the standing transfer offer of `anchor` to us (lead
    /// decision (46)): the first call reserves the successor and asks the
    /// offer's other creators inside the community for their links; a
    /// later call, once all have linked, creates the successor and
    /// publishes the acceptance. Answers with the creators still to link.
    #[derive(Debug)]
    CommunityAcceptTransfer { anchor: String },
    "CommunityAcceptTransfer", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => CommunityCreated
}

request! {
    /// Answer the transfer link request `request` (op hash, hex) in
    /// `anchor` that asks us, with our creator link (lead decision (46)).
    #[derive(Debug)]
    CommunityAnswerSuccessorLink { anchor: String, request: String },
    "CommunityAnswerSuccessorLink", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// Re-create `anchor` under a new anchor whose cert names it as
    /// `predecessor`, with us as its sole creator, and name the new anchor
    /// here as its successor (ADR 0011 "Successor community", plan E3.2
    /// S7s.4). Creator-only. `continuing` names the members (pseudonym
    /// hex) who get a sealed invite to it; absent, every current member
    /// does (lead decision (34)).
    CommunityPublishSuccessor {
        anchor: String,
        continuing: Option<Vec<String>>,
    },
    "CommunityPublishSuccessor", Write, Authenticated, None
        => CommunityCreated
}

request! {
    /// Follow `new_anchor`, a successor of `anchor`, by joining it with our
    /// invite sealed in its `invitesRecord` (lead decision (34)): both links
    /// are re-checked first and `anchor` is kept (plan E3.2 S7s.4).
    #[derive(Debug)]
    CommunityFollowSuccessor { anchor: String, new_anchor: String },
    "CommunityFollowSuccessor", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => CommunityJoined
}

request! {
    /// `anchor`'s successor snapshot (`dto::community::CommunitySuccessors`):
    /// the successors offered this session (lead decision (33)'s snapshot of
    /// `CommunitySuccessorOffered`) and the link requests asking us (of
    /// `SuccessorLinkRequested`, decision (46)).
    #[derive(Debug)]
    CommunitySuccessors { anchor: String },
    "CommunitySuccessors", Query, Authenticated, Some(AgentCapability::CommunitiesRead)
        => rekindle_types::dto::community::CommunitySuccessors
}

request! {
    /// Retire one of our own device keys in `anchor` above the highest op
    /// of it we hold (ADR 0022 rules 4 and 5): a lost or stolen device.
    /// `device_key` is the key's hex; this device's own key is refused (it
    /// re-enrols instead).
    #[derive(Debug)]
    CommunityDeviceRetire { anchor: String, device_key: String },
    "CommunityDeviceRetire", Write, Authenticated, None
        => EntryWritten
}

request! {
    /// Enrol this device in `anchor` with a fresh device key and its own
    /// `M(p,d)` (ADR 0022 rules 1-4): a second device, or one whose person
    /// re-joined (lead decision 63). Refused for a device already endorsed.
    #[derive(Debug)]
    CommunityDeviceEnrol { anchor: String },
    "CommunityDeviceEnrol", Write, Authenticated, None
        => DeviceEnrolled
}

request! {
    /// Re-enrol this device (ADR 0022 rules 4 and 9, plan E3.2
    /// S7d-keys.10): one `DeviceReEnrol` in every community this data root
    /// holds retires the copied key and endorses a fresh one. Committed
    /// from the backend-originated `ReEnrolDevice` review.
    #[derive(Debug)]
    CommunityDeviceReEnrol,
    "CommunityDeviceReEnrol", Write, Authenticated, None
        => DeviceReEnrolled
}

request! {
    /// Co-sign the re-admission of `member`'s fork-answering device key
    /// `device_key` (both hex) in `anchor` (ADR 0022 rules 7 and 8).
    #[derive(Debug)]
    CommunityDeviceReadmit {
        anchor: String,
        member: String,
        device_key: String,
    },
    "CommunityDeviceReadmit", Write, Authenticated, None
        => EntryWritten
}

request! {
    /// Create a community invite.
    #[derive(Debug)]
    InviteCreate {
        community: String,
        max_uses: u32,
        expires_seconds: Option<u64>,
    },
    "InviteCreate", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => CommunityInviteCreated
}

request! {
    /// List active invites for a community.
    #[derive(Debug)]
    InviteList { community: String },
    "InviteList", Query, Authenticated, Some(AgentCapability::CommunitiesRead)
        => Vec<CommunityInviteView>
}

request! {
    /// Revoke an invite by code.
    #[derive(Debug)]
    InviteRevoke {
        community: String,
        invite_code: String,
    },
    "InviteRevoke", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

// An invite carries the community's seed: whoever reads it can join. The rest
// is what a person wrote, and whom they chose.
redacted!(
    CommunityCreate { approval_required; name, description, co_creators },
    CommunityJoin { ; invite, display_name },
    CommunityUpdateInfo { anchor, icon_hash, banner_hash; name, description },
    CommunityReject { anchor, member_pseudonym; reason },
    CommunityPublishSuccessor { anchor; continuing },
);

domain! {
    /// A communities request.
    LifecycleRequest in Community::Lifecycle {
        CommunityCreate,
        CreatorRemove,
        CommunityCreateCancel,
        CreatorInviteAnswer,
        CommunityJoin,
        CommunityLeave,
        CommunityForget,
        CoCreationSnapshot,
        CommunityList,
        CommunityViews,
        CommunityMembers,
        CommunityInfo,
        CommunityUpdateInfo,
        CommunityApprove,
        CommunityReject,
        CommunityPendingMembers,
        CommunityOfferTransfer,
        CommunityWithdrawTransfer,
        CommunityAcceptTransfer,
        CommunityAnswerSuccessorLink,
        CommunityPublishSuccessor,
        CommunityFollowSuccessor,
        CommunitySuccessors,
        CommunityDeviceRetire,
        CommunityDeviceEnrol,
        CommunityDeviceReEnrol,
        CommunityDeviceReadmit,
        InviteCreate,
        InviteList,
        InviteRevoke,
    }
}
