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
    friend, identity, skin, FactorRequest, FriendRequest, IdentityRequest, IpcRequest, IpcResponse,
    NodeRequest, QuickWipeRequest, ServersRequest, SkinRequest,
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
) -> Result<Selection, IpcResponse> {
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
            use rekindle_ipc::protocol::GroupCallRequest;
            s.subject = Subject::Named {
                name: "Group call".into(),
            };
            if let GroupCallRequest::Start { invitees, .. } = request {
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
        IpcRequest::GameInviteSend { public_key, .. } => {
            dm::to_person(ctx, public_key, &mut s).await?;
        }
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
        IpcRequest::PresenceSet { .. }
        | IpcRequest::PresenceSetMessage { .. }
        | IpcRequest::ProfileSetNickname { .. }
        | IpcRequest::GamePresenceSet { .. }
        | IpcRequest::GamePresenceClear => {
            s.subject = unlocked_identity(ctx);
            s.reversibility = Reversibility::Undoable;
        }
        IpcRequest::SetReadReceiptsEnabled { .. } => {
            s.subject = unlocked_identity(ctx);
            s.reversibility =
                Reversibility::ReversibleByInverse(IntentKind::SetReadReceiptsEnabled);
        }
        IpcRequest::ProfileSetBio { .. } => {
            s.subject = unlocked_identity(ctx);
            // Friends already received it: setting another one reverses it.
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::SetBio);
        }
        IpcRequest::SetGameDetection { .. }
        | IpcRequest::SetAutoAway { .. }
        | IpcRequest::SetMediaDevice { .. } => {
            s.subject = unlocked_identity(ctx);
            // Local only: setting it back reverses it (plan E7.2).
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::SetPreferences);
        }
        // Asking the listed servers changes nothing we hold, but each server
        // asked learns our IP address, addresses friends and communities
        // supplied among them (plan E7.2 G4, r9 §7.2): one fact per server,
        // as `JoinGameServer`'s, recomputed at commit.
        IpcRequest::Servers(ServersRequest::Refresh) => {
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
        IpcRequest::Servers(ServersRequest::RecentRemove { .. }) => {
            s.subject = unlocked_identity(ctx);
            s.reversibility = Reversibility::Never;
        }
        IpcRequest::SetKeepActivityLog { enabled } => {
            s.subject = unlocked_identity(ctx);
            // Local only. Turning it on is set back by turning it off;
            // turning it off clears the feed, which nothing brings back.
            if *enabled {
                s.reversibility = Reversibility::ReversibleByInverse(IntentKind::SetPreferences);
            }
        }
        IpcRequest::SetShareCurrentGame { .. } => {
            s.subject = unlocked_identity(ctx);
            // Friends already saw the game: turning it off stops showing it.
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::ShareCurrentGame);
        }
        IpcRequest::GameHide { .. } | IpcRequest::GameUnhide { .. } => {
            s.subject = unlocked_identity(ctx);
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::ShareCurrentGame);
        }
        IpcRequest::SetShareGameTotals { .. } => {
            s.subject = unlocked_identity(ctx);
            // What friends already received stays with them (plan E7.2).
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::ShareGameTotals);
        }
        IpcRequest::ProfileSetAvatar { .. } => {
            s.subject = unlocked_identity(ctx);
            // The old picture is not kept: another one replaces it.
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::SetAvatar);
        }
        IpcRequest::AuditExport { .. } | IpcRequest::QuickWipe(QuickWipeRequest::Disarm(_)) => {
            s.subject = unlocked_identity(ctx);
        }
        IpcRequest::Factor(FactorRequest::SshKeyEnrol(_)) => {
            s.subject = unlocked_identity(ctx);
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::RevokeSshKey);
        }
        IpcRequest::Factor(FactorRequest::SshKeyRevoke(_)) => {
            s.subject = unlocked_identity(ctx);
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::EnrolSshKey);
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
            ServersRequest::FavouriteAdd { .. } | ServersRequest::FavouriteRemove { .. },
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
        IpcRequest::LinkOpen { url } => {
            // `validate_request` passed it; the host as the browser will
            // ask for it (punycode for an international name).
            let host = rekindle_link_preview::https_url(url)
                .ok()
                .and_then(|u| u.host_str().map(str::to_owned))
                .ok_or_else(|| IpcResponse::error(400, "invalid link"))?;
            s.subject = Subject::Link { host: host.clone() };
            discloses_ip_address(&mut s, Recipient::Site { host });
        }
        IpcRequest::GameLaunch {
            game_id,
            server,
            source,
        } => game_launch::selection(ctx, *game_id, server.as_ref(), *source, &mut s).await?,
        IpcRequest::VoiceJoin { channel, .. } => {
            s.subject = Subject::Named {
                name: channel.clone(),
            };
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::LeaveVoice);
        }
        IpcRequest::AgentRegister {
            name,
            public_key,
            capabilities,
            ..
        } => {
            s.subject = Subject::Named {
                name: format!(
                    "{name} — key {public_key} — capabilities: {}",
                    capabilities.join(", ")
                ),
            };
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::RevokeAgent);
        }
        IpcRequest::AgentRevoke { name } => {
            s.subject = Subject::Named { name: name.clone() };
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::RegisterAgent);
        }
        // The request itself is the subject (shutting the host down,
        // importing an archive, reloading policy, leaving voice), and the
        // rest are not intents (`COMMAND_TABLE`): the gate never selects
        // them.
        IpcRequest::Node(NodeRequest::Shutdown(_) | NodeRequest::Status(_))
        | IpcRequest::Factor(FactorRequest::Query(_) | FactorRequest::SshKeyList(_))
        | IpcRequest::Identity(
            IdentityRequest::Import(_) | IdentityRequest::List(_) | IdentityRequest::Show(_),
        )
        | IpcRequest::PolicyReload
        | IpcRequest::VoiceLeave
        | IpcRequest::PermissionCatalogue
        | IpcRequest::MediaDevicesGet
        | IpcRequest::PrekeyStatus
        | IpcRequest::PresenceGet
        | IpcRequest::GameTotalsGet
        | IpcRequest::LocalSearch { .. }
        | IpcRequest::HiddenGamesGet
        | IpcRequest::ActivityList { .. }
        | IpcRequest::InfoviewGet { .. }
        | IpcRequest::InstalledGamesGet
        | IpcRequest::Servers(ServersRequest::FavouritesGet | ServersRequest::View)
        | IpcRequest::FriendGameTotalsGet { .. }
        | IpcRequest::ProfileBioGet
        | IpcRequest::FriendBioGet { .. }
        | IpcRequest::AvatarGet { .. }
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
        | IpcRequest::AuditVerify
        | IpcRequest::Reading(_)
        | IpcRequest::Following(_)
        | IpcRequest::Draft(_)
        | IpcRequest::Workspace(_)
        | IpcRequest::IntentCommit { .. }
        | IpcRequest::IntentListHeld
        | IpcRequest::IntentCancel { .. }
        | IpcRequest::Undo { .. }
        | IpcRequest::Subscribe { .. }
        | IpcRequest::Unsubscribe { .. }
        | IpcRequest::NetworkStatus
        | IpcRequest::NetworkPeers
        | IpcRequest::Transfer(_) => {}
    }
    Ok(s)
}

fn unavailable(what: &str, e: impl std::fmt::Display) -> IpcResponse {
    IpcResponse::error_with_remediation(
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
    let presence = ctx.own_presence.view();
    match request {
        IpcRequest::PresenceSet { .. } => Some(IpcRequest::PresenceSet {
            status: presence.status,
        }),
        IpcRequest::PresenceSetMessage { .. } => Some(IpcRequest::PresenceSetMessage {
            message: presence.status_message,
        }),
        IpcRequest::ProfileSetNickname { .. } => Some(IpcRequest::ProfileSetNickname {
            display_name: ctx.identity_display_name(),
        }),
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
        IpcRequest::GamePresenceSet { .. } | IpcRequest::GamePresenceClear => {
            Some(presence.game.map_or(IpcRequest::GamePresenceClear, |game| {
                IpcRequest::GamePresenceSet {
                    game_name: game.game_name,
                    game_id: (game.game_id != 0).then_some(game.game_id),
                    elapsed_seconds: game.elapsed_seconds,
                    server_address: game.server_address,
                }
            }))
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
fn own_identity(ctx: &DaemonContext, public_key: &str) -> Result<Subject, IpcResponse> {
    let entries = super::identity::list(&ctx.root).map_err(|e| unavailable("the identities", e))?;
    let name = entries
        .into_iter()
        .find(|entry| entry.public_key == public_key)
        .map(|entry| entry.display_name)
        .ok_or_else(|| IpcResponse::error(404, "no such identity"))?;
    Ok(Subject::OwnIdentity { name })
}

/// What a lock or logout leaves undelivered (`repo::intent_facts::unsent`).
async fn unsent(ctx: &DaemonContext) -> Result<u32, IpcResponse> {
    let (Ok(owner), Ok(db)) = (ctx.require_owner(), ctx.require_db()) else {
        return Ok(0);
    };
    db.call(move |conn| rekindle_db::repo::intent_facts::unsent(conn, &owner))
        .await
        .map_err(|e| unavailable("the unsent work", e))
}

async fn friend_count(ctx: &DaemonContext) -> Result<u32, IpcResponse> {
    let (Ok(owner), Ok(db)) = (ctx.require_owner(), ctx.require_db()) else {
        return Ok(0);
    };
    let friends = db
        .call(move |conn| rekindle_db::repo::friends::load_all(conn, &owner))
        .await
        .map_err(|e| unavailable("the friends", e))?;
    Ok(u32::try_from(friends.len()).unwrap_or(u32::MAX))
}
