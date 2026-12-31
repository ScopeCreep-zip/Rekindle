//! Step 1, Select (plan D3.3, ADR 0019): the facts the host knows about a
//! request that is an intent, assembled from the crates that own them, for
//! the gate in `HostApi::call`. They are computed again at commit, so a
//! review whose facts changed is asked again.
//!
//! Facts the host cannot produce yet join with the port that brings their
//! producer (the channel message count at E3.1, calls and uploads at
//! E4.1/E5.1): none is a placeholder.

use rekindle_idempotency::intent_gate::Selection;
use rekindle_ipc::protocol::{
    friend, identity, profile, servers, skin, FactorRequest, FriendRequest, IdentityRequest,
    IpcRequest, NodeRequest, ProfileRequest, QuickWipeRequest, Refusal, ServersRequest,
    SkinRequest, VoiceRequest,
};
use rekindle_types::intent::{
    Escalation, Fact, IntentKind, IrreversibleReason, Notifies, Recipient, Reversibility, Subject,
};

use crate::daemon::dispatch::DaemonContext;

mod community;
mod community_messages;
mod dm;
mod events;
mod friends;
mod game_launch;
mod game_servers;
mod group_dm;
mod host;
mod own;
mod rich_messaging;

/// The selection for `request`, an intent of `kind`.
///
/// # Errors
/// A fact the review needs cannot be read (the database, or a community
/// whose governance is not loaded): the request is refused rather than
/// reviewed without it.
pub(crate) async fn select(
    ctx: &DaemonContext,
    request: &IpcRequest,
    kind: IntentKind,
) -> Result<Selection, Refusal> {
    let mut s = Selection {
        kind,
        subject: Subject::Named {
            name: request.name().to_string(),
        },
        facts: Vec::new(),
        escalations: Vec::new(),
        reversibility: Reversibility::Never,
        notifies: Notifies::Nobody,
    };
    match request {
        IpcRequest::GroupCall(request) => {
            use rekindle_ipc::protocol::{group_calls, GroupCallRequest};
            s.subject = Subject::Named {
                name: "Group call".into(),
            };
            if let GroupCallRequest::Start(group_calls::Start { invitees, .. }) = request {
                s.notifies = Notifies::Members(u32::try_from(invitees.len()).unwrap_or(u32::MAX));
            }
        }
        IpcRequest::Identity(
            IdentityRequest::Unlock(identity::Unlock { identity, .. })
            | IdentityRequest::Delete(identity::Delete { identity }),
        ) => {
            s.subject = own_identity(ctx, identity)?;
        }
        IpcRequest::Identity(IdentityRequest::Lock(_) | IdentityRequest::Logout(_)) => {
            s.subject = unlocked_identity(ctx);
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::Login);
            let unsent = unsent(ctx).await?;
            // The daemon holds no call and uploads nothing until E4.1 and
            // E5.1 bring those producers: both are true facts today.
            if unsent > 0 {
                s.escalations.push(Escalation::PendingWork {
                    unsent,
                    in_call: false,
                    uploading: false,
                });
            }
        }
        IpcRequest::Identity(IdentityRequest::Export(_)) => {
            s.subject = unlocked_identity(ctx);
        }
        IpcRequest::Identity(IdentityRequest::Rotate(_)) => {
            s.subject = unlocked_identity(ctx);
            s.notifies = Notifies::Members(friend_count(ctx).await?);
        }
        IpcRequest::Node(NodeRequest::Wipe(_))
        | IpcRequest::QuickWipe(QuickWipeRequest::Trigger(_)) => {
            s.subject = Subject::Named {
                name: "every identity on this device".into(),
            };
        }
        // The review names exactly what a trigger destroys and that it
        // cannot be undone.
        IpcRequest::QuickWipe(QuickWipeRequest::Arm(_)) => {
            s.subject = Subject::Named {
                name: crate::host::wipe::ARM_REVIEW.into(),
            };
        }
        IpcRequest::Identity(IdentityRequest::Create(identity::Create {
            display_name, ..
        })) => {
            s.subject = Subject::OwnIdentity {
                name: display_name
                    .clone()
                    .unwrap_or_else(|| "a new identity".into()),
            };
        }
        IpcRequest::Friend(request) => friends::selection(ctx, request, &mut s).await?,
        IpcRequest::Dm(request) => dm::selection(ctx, request, &mut s).await?,
        IpcRequest::Presence(_)
        | IpcRequest::Profile(_)
        | IpcRequest::Preferences(_)
        | IpcRequest::Game(_) => own::selection(ctx, request, &mut s).await?,
        IpcRequest::Outbox(request) => dm::outbox(ctx, request, &mut s).await?,
        IpcRequest::GroupDm(request) => group_dm::selection(ctx, request, &mut s).await?,
        IpcRequest::Lobby(request) => group_dm::lobby(ctx, request, &mut s).await?,
        IpcRequest::Disappearing(request) => group_dm::timer(ctx, request, &mut s).await?,
        #[cfg(all(feature = "webdriver-test", debug_assertions))]
        IpcRequest::WebdriverPostSkippingLocalPermission { channel, .. } => {
            community::select_channel_post(ctx, channel, &mut s)?;
        }
        #[cfg(all(feature = "webdriver-test", debug_assertions))]
        IpcRequest::WebdriverHoldGovernanceOps { .. }
        | IpcRequest::WebdriverReleaseGovernanceOps { .. } => {}
        IpcRequest::Community(request) => community::selection(ctx, request, &mut s).await?,
        // Asking the listed servers changes nothing we hold, but each server
        // asked learns our IP address, addresses friends and communities
        // supplied among them (plan E7.2 G4, r9 §7.2): one fact per server,
        // as `JoinGameServer`'s, recomputed at commit.
        IpcRequest::Servers(ServersRequest::Refresh(servers::Refresh)) => {
            let servers = crate::host::servers::refresh::disclosed(ctx).await?;
            s.subject = Subject::Named {
                name: match servers.len() {
                    1 => "1 server in the Servers view".into(),
                    n => format!("{n} servers in the Servers view"),
                },
            };
            s.reversibility = Reversibility::Never;
            for to in servers {
                discloses_ip_address(&mut s, to);
            }
        }
        // A forgotten server comes back only by visiting it again (plan E7.2 G3).
        IpcRequest::Servers(ServersRequest::RecentRemove(_)) => {
            s.subject = unlocked_identity(ctx);
            s.reversibility = Reversibility::Never;
        }
        IpcRequest::Host(request) => host::selection(ctx, request, &mut s)?,
        IpcRequest::QuickWipe(QuickWipeRequest::Disarm(_)) => {
            s.subject = unlocked_identity(ctx);
        }
        IpcRequest::Factor(FactorRequest::Enrol(_)) => {
            s.subject = unlocked_identity(ctx);
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::RevokeFactor);
        }
        IpcRequest::Factor(FactorRequest::Revoke(_)) => {
            s.subject = unlocked_identity(ctx);
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::EnrolFactor);
        }
        IpcRequest::Skin(SkinRequest::Import(skin::Import { .. })) => {
            s.subject = unlocked_identity(ctx);
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::RemoveSkin);
        }
        IpcRequest::Skin(SkinRequest::Remove(skin::Remove { id })) => {
            s.subject = Subject::Named { name: id.clone() };
        }
        // A favourite server is local only: adding undoes removing and back
        // (plan E7.2).
        IpcRequest::Skin(
            SkinRequest::Select(skin::Select { .. }) | SkinRequest::Keep(skin::Keep { .. }),
        )
        | IpcRequest::Servers(
            ServersRequest::FavouriteAdd(_) | ServersRequest::FavouriteRemove(_),
        ) => {
            s.subject = unlocked_identity(ctx);
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::SetPreferences);
        }
        IpcRequest::Skin(SkinRequest::SetLogin(skin::SetLogin { id })) => {
            s.subject = Subject::Named {
                name: "this device's login screen".into(),
            };
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::SetLoginSkin);
            // Only a built-in is Routine: any other skin will be shown
            // before unlock, to anyone at the screen (plan E7.7.2).
            if !id.starts_with(rekindle_skin::builtin::PREFIX) {
                s.escalations.push(Escalation::VisibleBeforeUnlock);
            }
        }
        IpcRequest::Voice(VoiceRequest::Join(join)) => {
            s.subject = Subject::Named {
                name: join.channel.clone(),
            };
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::LeaveVoice);
        }
        IpcRequest::Voice(VoiceRequest::SetMuted(_)) => {
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::SetMute);
        }
        IpcRequest::Voice(VoiceRequest::SetDeafened(_)) => {
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::SetDeafen);
        }
        IpcRequest::Node(NodeRequest::Attach(_)) => {
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::DetachNetwork);
        }
        IpcRequest::Node(NodeRequest::Detach(_)) => {
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::AttachNetwork);
        }
        // The request itself is the subject (shutting the host down,
        // importing an archive, leaving voice), and the
        // rest are not intents (`COMMAND_TABLE`): the gate never selects
        // them.
        IpcRequest::Node(NodeRequest::Shutdown(_) | NodeRequest::Status(_))
        | IpcRequest::Factor(FactorRequest::Query(_) | FactorRequest::List(_))
        | IpcRequest::Identity(
            IdentityRequest::Import(_) | IdentityRequest::List(_) | IdentityRequest::Show(_),
        )
        | IpcRequest::Voice(VoiceRequest::Leave(_) | VoiceRequest::Status(_))
        | IpcRequest::Servers(
            ServersRequest::FavouritesGet(servers::FavouritesGet)
            | ServersRequest::View(servers::View),
        )
        | IpcRequest::Skin(
            SkinRequest::List(skin::List)
            | SkinRequest::Get(skin::Get { .. })
            | SkinRequest::File(skin::File { .. })
            | SkinRequest::Frames(skin::Frames)
            | SkinRequest::ValidateDraft(skin::ValidateDraft { .. })
            | SkinRequest::DraftStart(skin::DraftStart { .. })
            | SkinRequest::ExportDraft(skin::ExportDraft { .. })
            | SkinRequest::DraftCheck(skin::DraftCheck { .. })
            | SkinRequest::ExportSchema(skin::ExportSchema { .. })
            | SkinRequest::RunAction(skin::RunAction { .. })
            | SkinRequest::SelectionSet(skin::SelectionSet { .. })
            | SkinRequest::ApplyFailed(skin::ApplyFailed { .. }),
        )
        | IpcRequest::Reading(_)
        | IpcRequest::Following(_)
        | IpcRequest::Draft(_)
        | IpcRequest::Workspace(_)
        | IpcRequest::IntentCommit { .. }
        | IpcRequest::IntentCancel { .. }
        | IpcRequest::Undo { .. }
        | IpcRequest::Subscribe { .. }
        | IpcRequest::Unsubscribe { .. }
        | IpcRequest::Transfer(_) => {}
    }
    Ok(s)
}

fn unavailable(what: &str, e: impl std::fmt::Display) -> Refusal {
    Refusal::with_remediation(
        503,
        format!("{what} cannot be read for review: {e}"),
        "retry once the identity's state has loaded",
    )
}

/// `s` sends our IP address to `to`: the review names it, and states why
/// the action can never be taken back (ADR 0019 reversibility).
pub(super) fn discloses_ip_address(s: &mut Selection, to: Recipient) {
    s.reversibility = Reversibility::NeverBecause(IrreversibleReason::DisclosureCannotBeRecalled {
        to: to.kind(),
    });
    s.facts.push(Fact::IpAddressLeaves { to });
}

/// The request that takes `request` back, computed from live state when
/// the action is selected (plan E1.1): the status, message, name or game it
/// replaces. `None` for an action that offers no undo.
pub(crate) fn inverse(
    ctx: &DaemonContext,
    request: &IpcRequest,
    reversibility: Reversibility,
) -> Option<IpcRequest> {
    if reversibility != Reversibility::Undoable {
        return None;
    }
    match request {
        IpcRequest::Presence(request) => own::presence_before(ctx, request),
        IpcRequest::Profile(ProfileRequest::SetNickname(_)) => Some(
            profile::SetNickname {
                display_name: ctx.identity_display_name(),
            }
            .into(),
        ),
        IpcRequest::Friend(FriendRequest::SetNickname(friend::SetNickname {
            public_key, ..
        })) => {
            let current = ctx
                .session
                .read()
                .as_ref()
                .and_then(|s| s.friends.get(public_key).map(|f| f.nickname.clone()))?;
            Some(IpcRequest::Friend(FriendRequest::SetNickname(
                friend::SetNickname {
                    public_key: public_key.clone(),
                    nickname: current,
                },
            )))
        }
        _ => None,
    }
}

/// The unlocked identity, by its own name.
fn unlocked_identity(ctx: &DaemonContext) -> Subject {
    Subject::OwnIdentity {
        name: ctx.identity_display_name(),
    }
}

/// An identity of this root, by the name its registry entry holds.
fn own_identity(ctx: &DaemonContext, public_key: &str) -> Result<Subject, Refusal> {
    let entries = super::identity::list(&ctx.root).map_err(|e| unavailable("the identities", e))?;
    let name = entries
        .into_iter()
        .find(|entry| entry.public_key == public_key)
        .map(|entry| entry.display_name)
        .ok_or_else(|| Refusal::new(404, "no such identity"))?;
    Ok(Subject::OwnIdentity { name })
}

/// What a lock or logout leaves undelivered (`repo::intent_facts::unsent`).
async fn unsent(ctx: &DaemonContext) -> Result<u32, Refusal> {
    let (Ok(owner), Ok(db)) = (ctx.require_owner(), ctx.require_db()) else {
        return Ok(0);
    };
    db.call(move |conn| rekindle_db::repo::intent_facts::unsent(conn, &owner))
        .await
        .map_err(|e| unavailable("the unsent work", e))
}

async fn friend_count(ctx: &DaemonContext) -> Result<u32, Refusal> {
    let (Ok(owner), Ok(db)) = (ctx.require_owner(), ctx.require_db()) else {
        return Ok(0);
    };
    let friends = db
        .call(move |conn| rekindle_db::repo::friends::load_all(conn, &owner))
        .await
        .map_err(|e| unavailable("the friends", e))?;
    Ok(u32::try_from(friends.len()).unwrap_or(u32::MAX))
}
