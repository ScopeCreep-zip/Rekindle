//! The selection of a friend, session-reset or verification request (plans
//! E2.1, E2.3): the person it is about, by our nickname and their key
//! fingerprint. An action toward a peer whose verified key changed is held
//! on `VerifiedKeyChanged` until the user acknowledges it.

use rekindle_idempotency::intent_gate::Selection;
use rekindle_ipc::protocol::{friend, FriendRequest, IpcResponse};
use rekindle_transport::operations::friend::verification;
use rekindle_types::intent::{Fact, IntentKind, Notifies, Reversibility, Subject};

use super::unavailable;
use crate::daemon::dispatch::DaemonContext;
use crate::host::adapters::friends::HostFriends;

/// Fill `s` for a friend, session-reset or verification request.
///
/// # Errors
/// The invite does not open, a key is not hex, the friend cannot be read,
/// or no session reset from this friend is pending.
pub(super) async fn selection(
    ctx: &DaemonContext,
    request: &FriendRequest,
    s: &mut Selection,
) -> Result<(), IpcResponse> {
    match request {
        FriendRequest::AddFromCode(friend::AddFromCode { code, .. }) => {
            let code = rekindle_types::friend_code::FriendCode::parse(code)
                .map_err(|e| IpcResponse::error(400, e.to_string()))?;
            s.subject = person(ctx, code.public_key.as_str()).await?;
            s.facts.push(Fact::PresenceVisible);
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::CancelRequest);
            s.notifies = Notifies::Subject;
        }
        FriendRequest::AddFromInvite(friend::AddFromInvite { invite }) => {
            let blob =
                rekindle_transport::operations::friend::open_invite(invite, ctx.clock.now_ms())
                    .map_err(|e| IpcResponse::error(400, e.to_string()))?;
            let fingerprint = hex::decode(&blob.public_key)
                .map(|key| rekindle_crypto::identity::key_fingerprint(&key))
                .map_err(|e| IpcResponse::error(400, format!("invite key: {e}")))?;
            // The inviter's name is theirs to choose: shown, never alone.
            s.subject = Subject::Person {
                local_nickname: None,
                display_name: Some(blob.display_name),
                fingerprint: fingerprint.clone(),
            };
            s.facts.push(Fact::Fingerprint { fingerprint });
            s.facts.push(Fact::PresenceVisible);
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::CancelRequest);
            s.notifies = Notifies::Subject;
        }
        FriendRequest::CancelRequest(friend::CancelRequest { public_key }) => {
            s.subject = person(ctx, public_key).await?;
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::AddFriend);
        }
        FriendRequest::RetryHandshake(friend::RetryHandshake { public_key }) => {
            // Our accept goes to them again: they are told.
            s.subject = person(ctx, public_key).await?;
            s.notifies = Notifies::Subject;
        }
        FriendRequest::InviteCreate(_) => {
            s.subject = Subject::Named {
                name: "a friend invite link".into(),
            };
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::CancelInvite);
        }
        FriendRequest::TokenRotate(_) => {
            // Every code already shared stops working; friends are untouched.
            s.subject = Subject::Named {
                name: "your friend code".into(),
            };
            s.reversibility = Reversibility::Never;
        }
        FriendRequest::InviteCancel(friend::InviteCancel { invite_id }) => {
            s.subject = Subject::Named {
                name: invite_id.clone(),
            };
        }
        FriendRequest::Block(friend::Block { public_key, .. }) => {
            s.subject = person(ctx, public_key).await?;
            s.facts.push(Fact::SessionDeleted);
            s.facts.push(Fact::PendingMessagesDropped);
            // Unblocking lets them ask again; the friendship needs them.
            s.reversibility = Reversibility::NeedsOthers;
        }
        FriendRequest::Unblock(friend::Unblock { public_key }) => {
            s.subject = person(ctx, public_key).await?;
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::BlockUser);
        }
        FriendRequest::SetNickname(friend::SetNickname { public_key, .. })
        | FriendRequest::GroupMove(friend::GroupMove { public_key, .. }) => {
            s.subject = person(ctx, public_key).await?;
            s.reversibility = if matches!(
                request,
                FriendRequest::SetNickname(friend::SetNickname { .. })
            ) {
                Reversibility::Undoable
            } else {
                Reversibility::ReversibleByInverse(IntentKind::MoveFriendToGroup)
            };
        }
        FriendRequest::GroupCreate(friend::GroupCreate { name })
        | FriendRequest::GroupRename(friend::GroupRename { name, .. }) => {
            s.subject = Subject::Named { name: name.clone() };
            s.reversibility = if matches!(
                request,
                FriendRequest::GroupCreate(friend::GroupCreate { .. })
            ) {
                Reversibility::ReversibleByInverse(IntentKind::DeleteFriendGroup)
            } else {
                Reversibility::ReversibleByInverse(IntentKind::RenameFriendGroup)
            };
        }
        FriendRequest::GroupDelete(friend::GroupDelete { group_id }) => {
            s.subject = Subject::Named {
                name: format!("friend group {group_id}"),
            };
        }
        FriendRequest::ResetStart(friend::ResetStart { public_key })
        | FriendRequest::Reinitiate(friend::Reinitiate { public_key }) => {
            s.subject = person(ctx, public_key).await?;
            s.facts.push(Fact::SessionKeptUntilReplaced);
            if matches!(
                request,
                FriendRequest::Reinitiate(friend::Reinitiate { .. })
            ) {
                s.facts.push(Fact::UnopenedMessagesLost);
            }
            s.notifies = Notifies::Subject;
        }
        FriendRequest::ResetAccept(friend::ResetAccept { public_key })
        | FriendRequest::ResetDecline(friend::ResetDecline { public_key }) => {
            s.subject = person(ctx, public_key).await?;
            let safety_number =
                rekindle_transport::operations::friend::session_reset::pending_safety_number(
                    &HostFriends::of(ctx),
                    public_key,
                )
                .ok_or_else(|| {
                    IpcResponse::error(404, "no session reset from this friend is pending")
                })?;
            s.facts.push(Fact::SafetyNumber { safety_number });
            s.notifies = Notifies::Subject;
            if matches!(
                request,
                FriendRequest::ResetAccept(friend::ResetAccept { .. })
            ) {
                s.escalations.extend(key_change(ctx, public_key).await?);
            }
        }
        FriendRequest::RotationAccept(friend::RotationAccept {
            public_key,
            new_key,
        })
        | FriendRequest::RotationDecline(friend::RotationDecline {
            public_key,
            new_key,
        }) => {
            // The key acted on is the new one the request names: its
            // fingerprint is the token (finding 79, research batch 13),
            // and the apply refuses it if the pending rotation is another
            // by then (M2).
            let new_key = reviewed_rotation(ctx, public_key, new_key)?;
            let old = person(ctx, public_key).await?;
            if let Subject::Person { fingerprint, .. } = &old {
                s.facts.push(Fact::KeyChanged {
                    old_fingerprint: fingerprint.clone(),
                    new_fingerprint: rekindle_crypto::identity::key_fingerprint(&new_key),
                });
            }
            s.subject = rotated_person(old, &new_key);
            let (old_safety_number, new_safety_number) =
                rekindle_transport::operations::friend::identity_rotation::pending_safety_numbers(
                    &HostFriends::of(ctx),
                    public_key,
                )
                .ok_or_else(|| {
                    IpcResponse::error(404, "no identity rotation from this friend is pending")
                })?;
            s.facts.push(Fact::SafetyNumberChanged {
                old_safety_number,
                new_safety_number,
            });
            if matches!(
                request,
                FriendRequest::RotationAccept(friend::RotationAccept { .. })
            ) {
                // The old session and verification are dropped; reversing
                // it needs the friend to rotate again.
                s.facts.push(Fact::SessionDeleted);
                s.reversibility = Reversibility::NeedsOthers;
            }
        }
        FriendRequest::MarkVerified(friend::MarkVerified { peer })
        | FriendRequest::ClearVerification(friend::ClearVerification { peer }) => {
            s.subject = person(ctx, peer).await?;
            let safety_number = verification::safety_number(&HostFriends::of(ctx), peer)
                .ok_or_else(|| unavailable("the safety number", "no identity is unlocked"))?;
            s.facts.push(Fact::SafetyNumber { safety_number });
            s.reversibility = Reversibility::ReversibleByInverse(
                if matches!(
                    request,
                    FriendRequest::MarkVerified(friend::MarkVerified { .. })
                ) {
                    IntentKind::ClearVerification
                } else {
                    IntentKind::MarkVerified
                },
            );
        }
        FriendRequest::Accept(friend::Accept { public_key, .. }) => {
            s.subject = person(ctx, public_key).await?;
            s.facts.push(Fact::PresenceVisible);
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::RemoveFriend);
            s.notifies = Notifies::Subject;
        }
        FriendRequest::Reject(friend::Reject { public_key }) => {
            s.subject = person(ctx, public_key).await?;
            s.notifies = Notifies::Subject;
        }
        FriendRequest::Remove(friend::Remove { public_key }) => {
            s.subject = person(ctx, public_key).await?;
            s.facts.push(Fact::SessionDeleted);
            s.facts.push(Fact::PendingMessagesDropped);
            s.reversibility = Reversibility::NeedsOthers;
            s.notifies = Notifies::Subject;
        }
        // Reads: not intents (`COMMAND_TABLE`), so the gate never selects
        // them.
        FriendRequest::List(_)
        | FriendRequest::Requests(_)
        | FriendRequest::InviteList(_)
        | FriendRequest::BlockedList(_)
        | FriendRequest::Code(_)
        | FriendRequest::SafetyNumber(friend::SafetyNumber { .. }) => {}
    }
    Ok(())
}

/// `VerifiedKeyChanged` while the key we verified for `peer` changed and
/// the change is unacknowledged (`signal_identities::verified_key_changed`);
/// nothing while locked (the request then fails on its own).
pub(super) async fn key_change(
    ctx: &DaemonContext,
    peer: &str,
) -> Result<Option<rekindle_types::intent::Escalation>, IpcResponse> {
    if ctx.require_owner().is_err() {
        return Ok(None);
    }
    verification::key_change(&HostFriends::of(ctx), peer)
        .await
        .map_err(|e| unavailable("the peer's key verification", e))
}

/// `old` (a person named by the key they rotate from) as named by `new`:
/// its fingerprint, the old key's beside it, and our nickname as one given
/// for the previous key.
fn rotated_person(old: Subject, new: &[u8; 32]) -> Subject {
    let Subject::Person {
        local_nickname,
        display_name,
        fingerprint: _,
    } = old
    else {
        return old;
    };
    Subject::Person {
        local_nickname: local_nickname
            .map(|name| rekindle_db::repo::friends::for_previous_key(&name)),
        display_name,
        fingerprint: rekindle_crypto::identity::key_fingerprint(new),
    }
}

/// A person: the fingerprint of the key acted on, which is the confirm
/// token (`Subject::typed_name`); our nickname and their display name are
/// labels shown beside it, never alone and never typed (finding 79).
pub(super) async fn person(ctx: &DaemonContext, public_key: &str) -> Result<Subject, IpcResponse> {
    let fingerprint = hex::decode(public_key)
        .map(|bytes| rekindle_crypto::identity::key_fingerprint(&bytes))
        .map_err(|e| IpcResponse::error(400, format!("public key: {e}")))?;
    let (Ok(owner), Ok(db)) = (ctx.require_owner(), ctx.require_db()) else {
        return Ok(Subject::Person {
            local_nickname: None,
            display_name: None,
            fingerprint,
        });
    };
    let pk = public_key.to_string();
    let names = db
        .call(move |conn| rekindle_db::repo::friends::names(conn, &owner, &pk))
        .await
        .map_err(|e| unavailable("the friend", e))?;
    let (local_nickname, display_name) = names.unwrap_or((None, None));
    Ok(Subject::Person {
        local_nickname,
        display_name,
        fingerprint,
    })
}

/// `new_key`, the rotation key a request names, when it is `peer`'s
/// pending rotation; a rotation replaced since is a conflict, and its own
/// review is the one held (finding 79 review, M2).
fn reviewed_rotation(
    ctx: &DaemonContext,
    peer: &str,
    new_key: &str,
) -> Result<[u8; 32], IpcResponse> {
    let named = rekindle_types::key_format::public_key_hex(new_key)
        .map_err(|e| IpcResponse::error(400, format!("new key: {e}")))?
        .to_bytes();
    match rekindle_transport::operations::friend::identity_rotation::pending_key(
        &HostFriends::of(ctx),
        peer,
    ) {
        None => Err(IpcResponse::error(
            404,
            "no identity rotation from this friend is pending",
        )),
        Some(pending) if pending != named => Err(IpcResponse::error(
            409,
            "the identity rotation changed since it was reviewed: review the new one",
        )),
        Some(pending) => Ok(pending),
    }
}
