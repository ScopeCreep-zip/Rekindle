//! The `FriendRequest` and `FriendAccept` receive handlers: the stored
//! request, the friend state, and the crossing-request short-circuit
//! (`super::lifecycle`). A request's receipt is its `app_call` return; an
//! accept arrives as the first payload of the PreKeyInit that opened our
//! session with the sender (plan E2.3).

use rekindle_codec::capnp_codec::direct::{DmTypeId, RequestAuth};
use rekindle_types::friend::FriendshipState;
use rekindle_types::subscription_events::{FriendEvent, SubscriptionEvent};

use super::lifecycle::accept_crossing_request;
use super::{IncomingFriendAccept, IncomingFriendRequest};
use crate::operations::dm;
use crate::operations::friend::{invites, state, FriendError, FriendHost};

/// What storing an incoming request did.
enum Persisted {
    /// A new request, held for the user.
    New,
    /// The same request again (a retry whose receipt was lost).
    Held,
    /// Our own request to them was stored while theirs was on its way in:
    /// a crossing, nothing held.
    Crossing,
}

/// Store the request; persisted before the event, so the row exists when a
/// window acts on it (B5/P3.1). The same request again (a retry whose
/// receipt was lost) changes nothing. Our `pending_out` row is read in the
/// same database call as the store: an add of ours that stored its friend
/// after this request's friendship was read is a crossing, never a request
/// held beside ours (RV2: held beside it, neither side answered).
async fn persist_request(
    host: &dyn FriendHost,
    req: &IncomingFriendRequest<'_>,
) -> Result<Persisted, FriendError> {
    let owner = state::owner(host)?;
    let pk = req.sender_hex.to_string();
    let dn = req.display_name.to_string();
    let msg = req.message.to_string();
    let pdk = req.profile_dht_key.to_string();
    let rb = req.route_blob.to_vec();
    let mdk = req.mailbox_dht_key.to_string();
    let (rik, rw) = (req.reply.record_key.clone(), req.reply.writer.clone());
    let crk = req.chain_record_key.to_string();
    let iid = match req.auth {
        RequestAuth::Invite(id) => Some(id.clone()),
        RequestAuth::Token(_) => None,
    };
    let now = host.clock().now_ms_i64();
    state::db_call!(host, "store friend request", move |conn| {
        if rekindle_db::repo::friends::is_pending_out(conn, &owner, &pk)? {
            return Ok(Persisted::Crossing);
        }
        let new = rekindle_db::repo::pending_requests::upsert(
            conn,
            &owner,
            &rekindle_db::repo::pending_requests::Incoming {
                public_key: &pk,
                display_name: &dn,
                message: &msg,
                received_at: now,
                profile_dht_key: &pdk,
                route_blob: &rb,
                mailbox_dht_key: &mdk,
                invite_id: iid.as_deref(),
                reply_inbox_key: &rik,
                reply_writer: &rw,
                chain_record_key: &crk,
            },
        )?;
        Ok(if new { Persisted::New } else { Persisted::Held })
    })
    .await
}

/// A request that answers one of our invites: one answering a cancelled,
/// expired, already-used or unknown invite is rejected; `false` when the
/// request goes no further.
async fn admit_invite(
    host: &dyn FriendHost,
    req: &IncomingFriendRequest<'_>,
    invite_id: &str,
) -> bool {
    match invites::admits_request(host, invite_id, req.sender_hex).await {
        Ok(true) => {
            invites::mark_responded(host, invite_id, req.sender_hex);
            true
        }
        Ok(false) => {
            // Silent to the requester (LV23 review L2): their request
            // expires unanswered.
            tracing::info!(from = %req.sender_hex, %invite_id, "dropping request for a closed invite");
            false
        }
        Err(e) => {
            // Unreadable invite state: drop rather than accept a request
            // that may answer a closed invite; the sender retries.
            tracing::warn!(from = %req.sender_hex, %invite_id, error = %e,
                "invite status unreadable; dropping request");
            false
        }
    }
}

/// A request carrying a friend-code token: admitted only when it is our
/// current token, compared in constant time. A stale or wrong token is
/// dropped silently — no reply, so a guesser learns nothing (plan E2.5,
/// D17).
async fn admit_token(host: &dyn FriendHost, req: &IncomingFriendRequest<'_>, token: &str) -> bool {
    let Ok(owner) = state::owner(host) else {
        return false;
    };
    let ours = state::db_call!(host, "read friend token", move |conn| {
        rekindle_db::repo::identity::friend_request_token(conn, &owner)
    })
    .await;
    let admitted = match ours {
        Ok(Some(ours)) => rekindle_types::key_format::friend_request_token(&ours)
            .is_ok_and(|ours| rekindle_secrets::friend_token::matches(&ours, token)),
        Ok(None) => false,
        Err(e) => {
            tracing::warn!(error = %e, "friend token unreadable; dropping request");
            false
        }
    };
    if !admitted {
        tracing::debug!(from = %req.sender_hex, "friend request token refused — dropped");
    }
    admitted
}

/// The admission of a request from a stranger: by our friend-code token,
/// or by one of our invites — the two paths stay apart.
async fn admit(host: &dyn FriendHost, req: &IncomingFriendRequest<'_>) -> bool {
    match req.auth {
        RequestAuth::Token(token) => admit_token(host, req, token).await,
        RequestAuth::Invite(invite_id) => admit_invite(host, req, invite_id).await,
    }
}

/// A request from a friend we accepted. With an established session it is
/// a network retry (our receipt never reached them), and the call's return
/// answers it. With none, or only our unanswered init, our accept never
/// opened a session on their side (it failed, or was lost with a restart):
/// it is opened again (B7), off the call's return.
fn reopen_unanswered(host: &dyn FriendHost, sender: &str) {
    let (owned, peer) = (host.owned(), sender.to_string());
    host.scope().spawn_or_drop("reopen first contact", async move {
        let host = owned.as_ref();
        let (Ok(db), Ok(local), Ok(address)) = (
            host.db(),
            host.local_party(),
            dm::frame::peer_address(&peer),
        ) else {
            return;
        };
        match rekindle_db::ratchet::is_established(&db, &local.owner(), &address).await {
            Ok(true) => {
                tracing::info!(from = %peer, "friend request from an accepted friend — a retry");
            }
            Ok(false) => {
                tracing::info!(from = %peer,
                    "friend request from an accepted friend with no session — opening it again");
                crate::operations::prekeys::open_or_fail(host, &peer, DmTypeId::FriendAccept)
                    .await;
            }
            Err(e) => tracing::warn!(from = %peer, error = %e, "session state unreadable"),
        }
    });
}

/// An incoming friend request, applied once: the same request again stores
/// nothing new and raises no second event (plan audit G4). Whether it is
/// done, or why its store failed: [`FriendError::Invalid`] when the
/// request's own values were at fault (a judged refusal), anything else
/// ours; either way the sender is not receipted.
///
/// # Errors
/// The store failed.
pub(crate) async fn on_friend_request(
    host: &dyn FriendHost,
    req: &IncomingFriendRequest<'_>,
) -> Result<(), FriendError> {
    let status = state::friendship(host, req.sender_hex);
    // A stranger (or a friend we are removing) is admitted first; nothing
    // of a refused request is kept, not even its route.
    if matches!(status, None | Some(FriendshipState::Removing)) && !admit(host, req).await {
        return Ok(());
    }
    if !req.route_blob.is_empty() {
        if let Ok(node) = host.node() {
            dm::route::cache(&node, req.sender_hex, req.route_blob.to_vec());
        }
    }

    // The conversation's gate, then the stored state (I1): a re-add, an
    // accept or a removal of ours lands wholly before or after this.
    let gate = crate::operations::friend::ParticipantGate::lock(host, req.sender_hex).await;
    match state::stored_friendship(host, req.sender_hex).await? {
        Some(FriendshipState::PendingOut) => {
            drop(gate);
            tracing::info!(from = %req.sender_hex, "cross-request detected — auto-accepting");
            accept_crossing_request(host, req).await;
            return Ok(());
        }
        Some(FriendshipState::Accepted) => {
            reopen_unanswered(host, req.sender_hex);
            return Ok(());
        }
        Some(FriendshipState::Removing) => {
            // We removed them: the stale row goes, and the request is a
            // fresh contact.
            match state::write_forget_removing(host, req.sender_hex).await {
                state::Written::Applied => {}
                state::Written::Unchanged => {
                    tracing::debug!(from = %req.sender_hex,
                        "the removal ended under the gate — request left to its next retry");
                    return Ok(());
                }
                state::Written::Failed => {
                    return Err(FriendError::Failed("stale friend row not forgotten".into()));
                }
            }
            state::take(host, req.sender_hex);
            // The ended friendship's chain goes with its row, in the same
            // hold: an accept makes the new friendship its own record.
            host.forget_participant_writer(&gate);
            tracing::info!(from = %req.sender_hex,
                "received friend request from Removing peer — treating as new request");
        }
        None => {}
    }

    let persisted = persist_request(host, req).await;
    drop(gate);
    match persisted {
        Ok(Persisted::New) => {}
        Ok(Persisted::Crossing) => {
            tracing::info!(from = %req.sender_hex, "cross-request detected at the store — auto-accepting");
            accept_crossing_request(host, req).await;
            return Ok(());
        }
        Ok(Persisted::Held) => {
            tracing::debug!(from = %req.sender_hex, "friend request already held — a retry");
            return Ok(());
        }
        Err(e) => {
            tracing::warn!(from = %req.sender_hex, error = %e,
                "failed to persist friend request — skipping the event to avoid phantom UI state");
            return Err(e);
        }
    }
    host.publish(SubscriptionEvent::Friend(FriendEvent::RequestReceived {
        from_key: req.sender_hex.to_string(),
        display_name: req.display_name.to_string(),
        message: req.message.to_string(),
    }));
    Ok(())
}

/// An incoming friend accept: the friend `Accepted` with the records it
/// named and their profile watched. The session is already open (the
/// PreKeyInit that carried it). Whether it is done: `false` when the store
/// failed, so the message is kept for the replay.
pub(crate) async fn on_friend_accept(host: &dyn FriendHost, a: &IncomingFriendAccept<'_>) -> bool {
    if !a.route_blob.is_empty() {
        if let Ok(node) = host.node() {
            dm::route::cache(&node, a.sender_hex, a.route_blob.clone());
        }
    }
    // The store first, then the projection (D1), under the conversation's
    // gate (I1) and only from our request still waiting (I2, finding 2 of
    // the third #113 review): a removal, cancel or expiry committed before
    // this accept leaves it a logged no-op.
    let gate = crate::operations::friend::ParticipantGate::lock(host, a.sender_hex).await;
    let stored = match state::owner(host) {
        Ok(owner) => {
            let pk = a.sender_hex.to_string();
            let profile = Some(a.profile_dht_key.to_string()).filter(|k| !k.is_empty());
            let mailbox = Some(a.mailbox_dht_key.to_string()).filter(|k| !k.is_empty());
            let list = crate::operations::friend::list_record::list_write(host);
            state::db_call!(host, "store accepted friend", move |conn| {
                rekindle_db::repo::friends::changing_list_when(conn, &owner, list, |conn| {
                    let keys = rekindle_db::repo::friends::RecordKeys {
                        profile: profile.as_deref(),
                        mailbox: mailbox.as_deref(),
                    };
                    rekindle_db::repo::friends::accept_with_records(conn, &owner, &pk, None, keys)
                        .map(|applied| applied.then_some(()))
                })
            })
            .await
        }
        Err(e) => Err(e),
    };
    match stored {
        Ok(Some(())) => {}
        Ok(None) => {
            tracing::info!(from = %a.sender_hex,
                "ignoring FriendAccept — no request of ours to them is waiting");
            return true;
        }
        Err(e) => {
            tracing::error!(from = %a.sender_hex, error = %e, "accepted friend not stored");
            return false;
        }
    }
    state::update(host, a.sender_hex, |f| {
        f.handshake_error = None;
        if !a.profile_dht_key.is_empty() {
            f.dht_record_key = Some(a.profile_dht_key.to_string());
        }
        if !a.mailbox_dht_key.is_empty() {
            f.mailbox_dht_key = Some(a.mailbox_dht_key.to_string());
        }
        f.friendship_state = FriendshipState::Accepted;
    });
    // Released before anything is sent: each append takes it per write.
    drop(gate);
    state::settle_answered_request(host, a.sender_hex).await;
    // Our request settled: its reply inbox is released (plan RV2).
    host.sync_reply_inboxes().await;
    if !a.profile_dht_key.is_empty() {
        host.watch_friend(a.sender_hex, a.profile_dht_key).await;
    }
    // Their presence key and their chain came with the accept (decision 67
    // item 2): applied as their `FriendsKey` and `StreamRecord` are, now
    // that they are accepted, so their first presence and first DM reach
    // us by the chain's watch even while no call between us lands (F3).
    if !crate::operations::friend::presence_key::on_friends_key(host, a.sender_hex, a.friends_key)
        .await
    {
        return false;
    }
    if !crate::operations::dm::stream::adopt_chain(host, a.sender_hex, a.chain_record_key).await {
        return false;
    }
    crate::operations::friend::presence_key::send(host, a.sender_hex).await;
    crate::operations::friend::game_totals::send(host, a.sender_hex).await;
    crate::operations::friend::bio::send(host, a.sender_hex).await;
    let display_name = state::friend(host, a.sender_hex)
        .map_or_else(|| a.sender_hex.to_string(), |f| f.display_name);
    crate::operations::friend::list_record::queued(host, "their accept");
    host.publish(SubscriptionEvent::Friend(FriendEvent::Accepted {
        peer_key: a.sender_hex.to_string(),
        display_name: Some(display_name),
    }));
    // What they wrote before this accept reached us (plan E2.5i R2-2).
    crate::operations::direct::held::release_soon(host, a.sender_hex);
    // What we wrote before it, deferred for want of a session, goes now.
    crate::operations::dm::route::reachable_again(host, a.sender_hex, "their accept");
    true
}

/// A friend's accept reached us but its session did not open: the row stays
/// pending and says why (plan C7.25). First contact going wrong, not a
/// broken trusted session, so it never points at the reset flow.
pub(crate) fn on_accept_failed(host: &dyn FriendHost, sender: &str, reason: String) {
    if state::friendship(host, sender) != Some(FriendshipState::PendingOut) {
        return;
    }
    state::update(host, sender, |f| f.handshake_error = Some(reason.clone()));
    host.publish(SubscriptionEvent::Friend(FriendEvent::HandshakeFailed {
        peer_key: sender.to_string(),
        reason,
    }));
}
