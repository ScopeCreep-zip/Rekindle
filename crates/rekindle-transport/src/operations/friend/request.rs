//! The `FriendRequest` we send (plan E2.5, D17), built once for both
//! deliveries: by `app_call` for a friend code, and into an invite's
//! request inbox for an invite.

use std::time::Duration;

use rekindle_codec::capnp_codec::direct::{DirectBody, FriendRequest, RequestAuth};
use rekindle_records::port::RouteClass;

use super::error::FriendError;
use super::host::FriendHost;
use super::state;

/// How long a friend request waits for our route, when it is built within
/// seconds of unlock (B4/P3.2) or while our General route is being
/// replaced: the route it carries spares the receiver a profile read.
const ROUTE_WAIT: Duration = Duration::from_secs(5);

/// Our request carrying `message`, admitted by `auth`: it names our
/// profile, whose device list leads to our prekey record (plan E2.4), our
/// mailbox, and our live route for the answer when we hold one. Our dm
/// chain record is named by [`named_chain`] once their friend row exists
/// (the row holds the record's key); it is built before that row, so a
/// request that cannot be built leaves no row behind.
///
/// A request built while we hold no live route (ours died and its
/// replacement is not up, live finding LF5) carries none, as an accept
/// may (`dm::send_friend_accept`): the receiver answers over the route
/// our profile publishes, which it reads at each attempt of its answer
/// (`dm::send::call_datagram_answer`; `inbound::incoming` caches only a
/// carried route), so the request is never held back for our route.
///
/// # Errors
/// Our profile is not published yet.
pub(crate) async fn build(
    host: &dyn FriendHost,
    message: &str,
    auth: RequestAuth,
) -> Result<DirectBody, FriendError> {
    let own = state::own_identity(host)?;
    if own.profile_dht_key.is_empty() {
        // A request naming no profile leaves the receiver no prekey
        // record to open the session from (plan E2.4).
        return Err(FriendError::NotReady(
            "our profile is not published yet — try again in a moment".to_string(),
        ));
    }
    let reply = super::inbox::create_reply(host).await?;
    let routes = host.node()?.routes();
    let route_blob = if let Ok(blob) =
        tokio::time::timeout(ROUTE_WAIT, routes.available_own(RouteClass::General)).await
    {
        blob
    } else {
        tracing::info!("friend request built without our route: none is live");
        Vec::new()
    };
    Ok(DirectBody::FriendRequest(FriendRequest {
        display_name: own.display_name,
        message: message.to_string(),
        profile_dht_key: own.profile_dht_key,
        route_blob,
        mailbox_dht_key: own.mailbox_dht_key,
        auth,
        reply,
        chain_record_key: String::new(),
    }))
}

/// `request` (from [`build`]) naming our dm chain record to `to`, now that
/// their friend row holds it (decision 67 item 2): made locally, like the
/// reply inbox, its `HEAD` published before each attempt of the request's
/// row (`dm::first_contact_durable::chain_published`), so the key the
/// accepter adopts always names a record it finds. No `StreamRecord`
/// follows: the record is held from here on, so our first append finds it.
///
/// # Errors
/// The record could not be made or stored.
pub(crate) async fn named_chain(
    host: &dyn FriendHost,
    to: &str,
    mut request: DirectBody,
) -> Result<DirectBody, FriendError> {
    if let DirectBody::FriendRequest(r) = &mut request {
        let gate = super::ParticipantGate::lock(host, to).await;
        r.chain_record_key = host.participant_writer(&gate).await?.record_key;
    }
    Ok(request)
}

/// Record on `peer`'s row the reply inbox `request` carries (plan RV2),
/// once the row exists, and hold exactly the open requests' inboxes.
///
/// # Errors
/// The row could not be written.
pub(crate) async fn remember_reply(
    host: &dyn FriendHost,
    peer: &str,
    request: &DirectBody,
) -> Result<(), FriendError> {
    let DirectBody::FriendRequest(request) = request else {
        return Ok(());
    };
    let owner = state::owner(host)?;
    let (pk, key) = (peer.to_owned(), request.reply.record_key.clone());
    state::db_call!(host, "store reply inbox", move |conn| {
        rekindle_db::repo::friends::set_reply_inbox(conn, &owner, &pk, &key)
    })
    .await?;
    host.sync_reply_inboxes().await;
    Ok(())
}
