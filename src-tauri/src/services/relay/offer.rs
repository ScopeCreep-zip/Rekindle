//! Carol's side of Strand Relay (architecture §13.2 step 1-2):
//! allocate a dedicated private route on Veilid distinct from her
//! personal route, persist the (friend → route_id) mapping, and ship
//! the route blob to the friend in a `RelayOffer` (0x0130) by `app_call`,
//! answered with a `RelayOfferAck` (0x0132) frame.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use rekindle_lifecycle::SessionScope;
use rekindle_route::own_routes::{AllocError, OwnRoutes};
use rekindle_transport::operations::friend::FriendHost;
use tokio_util::sync::CancellationToken;
use veilid_core::RouteId;

use rekindle_codec::capnp_codec::direct::{DirectBody, RelayOffer, RelayOfferAck, RelayWithdraw};

use rekindle_db::Db;
use rusqlite::OptionalExtension as _;

use crate::db_helpers::db_call;
use crate::state::AppState;
use crate::state_helpers;

type RelayRouteOwner = OwnRoutes<rekindle_protocol::own_routes::VeilidRouteAllocator>;
type PendingRoutes = tokio::sync::Mutex<RelayRoutes>;

const OFFER_RETRY_DELAY: Duration = Duration::from_secs(30);

#[derive(Default)]
struct RelayRoutes {
    superseded: Vec<String>,
    current: Option<RelayPublication>,
}

struct RelayPublication {
    id: String,
    body: DirectBody,
    acknowledged: bool,
}

#[derive(Clone, Copy)]
enum OfferCause<'a> {
    Volunteer,
    Dead(&'a str),
    Restore(&'a str),
}

impl<'a> OfferCause<'a> {
    fn replaced_id(self) -> Option<&'a str> {
        match self {
            Self::Volunteer => None,
            Self::Dead(id) | Self::Restore(id) => Some(id),
        }
    }
}

/// Serialize offers and revokes for each peer. Keep earlier IDs until an
/// ACK establishes which route the peer has persisted.
#[derive(Default)]
pub(crate) struct RelayOffers {
    peers: Mutex<HashMap<(String, String), Arc<PendingRoutes>>>,
}

impl RelayOffers {
    fn pending(&self, owner: &str, friend: &str) -> Arc<PendingRoutes> {
        Arc::clone(
            self.peers
                .lock()
                .entry((owner.to_owned(), friend.to_owned()))
                .or_default(),
        )
    }
}

/// Volunteer to relay messages to `friend_public_key` (Carol → Bob).
///
/// 1. Allocate a fresh Veilid private route distinct from our personal one.
/// 2. Persist `(friend_public_key → route_id, blob)` so the inbound
///    `RelayEnvelope` dispatcher knows which friend is the intended target;
///    the route this replaces stays live while the peer persists the offer.
/// 3. Send a `RelayOffer` by `app_call` so Bob can publish the blob in
///    his pool; his `RelayOfferAck` says whether he did.
pub async fn volunteer_relay(
    state: &Arc<AppState>,
    pool: &Db,
    friend_public_key: &str,
) -> Result<(), String> {
    offer_relay(state, pool, friend_public_key, OfferCause::Volunteer).await
}

/// Veilid reported these local routes dead (`RouteChange`): each friend
/// whose relay route is among them gets a fresh offer, so their pool does
/// not keep a route that reaches nobody (plan C7.9f). Our own routes are
/// not in the table, so this matches relay routes only.
pub async fn on_dead_relay_routes(state: &Arc<AppState>, pool: &Db, dead: &[veilid_core::RouteId]) {
    let owner_key = state_helpers::owner_key_or_default(state);
    if owner_key.is_empty() || dead.is_empty() {
        return;
    }
    let dead_ids: Vec<String> = dead.iter().map(ToString::to_string).collect();
    let friends = match volunteered_routes(pool, owner_key).await {
        Ok(friends) => friends,
        Err(e) => {
            tracing::warn!(error = %e, "relay volunteers unreadable; dead relay routes not re-offered");
            return;
        }
    };
    for (friend, dead_id) in friends.into_iter().filter(|(_, id)| dead_ids.contains(id)) {
        match offer_relay(state, pool, &friend, OfferCause::Dead(&dead_id)).await {
            Ok(()) => tracing::info!(friend = %friend, "dead relay route handled"),
            Err(e) => {
                tracing::warn!(friend = %friend, error = %e, "relay route died; re-volunteer failed");
            }
        }
    }
}

/// Replace persisted offers whose routes were purged before the node attached.
pub(crate) async fn restore_offers(
    state: Arc<AppState>,
    pool: Db,
    owner: String,
    stop: CancellationToken,
) {
    let Some(friends) = stop
        .run_until_cancelled(volunteered_routes(&pool, owner))
        .await
    else {
        return;
    };
    let friends = match friends {
        Ok(friends) => friends,
        Err(error) => {
            tracing::warn!(%error, "relay volunteers unreadable at unlock");
            return;
        }
    };
    let (state, pool, stop) = (&state, &pool, &stop);
    futures::future::join_all(friends.iter().map(|(friend, id)| async move {
        while !stop.is_cancelled() {
            match offer_relay(state, pool, friend, OfferCause::Restore(id)).await {
                Ok(()) => break,
                Err(error) => tracing::debug!(%friend, %error, "restoring relay offer will retry"),
            }
            // In particular, a spent route budget may refill while this
            // identity is still unlocked.
            if stop
                .run_until_cancelled(tokio::time::sleep(OFFER_RETRY_DELAY))
                .await
                .is_none()
            {
                break;
            }
        }
    }))
    .await;
}

async fn volunteered_routes(pool: &Db, owner: String) -> Result<Vec<(String, String)>, String> {
    db_call(pool, move |conn| {
        let mut stmt = conn.prepare(
            "SELECT friend_public_key, relay_route_id FROM strand_relay_volunteered \
             WHERE owner_key = ?1",
        )?;
        let rows = stmt.query_map(rusqlite::params![owner], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        rows.collect()
    })
    .await
}

async fn offer_relay(
    state: &Arc<AppState>,
    pool: &Db,
    friend_public_key: &str,
    cause: OfferCause<'_>,
) -> Result<(), String> {
    let routes = state_helpers::own_routes(state).ok_or("own routes unavailable")?;
    let session = state_helpers::login_scope(state).ok_or("no identity")?;
    let host = state_helpers::friend_host(state)?;
    let owner_key = state_helpers::owner_key_or_default(state);
    if owner_key.is_empty() {
        return Err("no identity".into());
    }
    let pending = state.relay_offers.pending(&owner_key, friend_public_key);
    let mut relay = pending.lock().await;
    let replaced_id = cause.replaced_id();
    if let Some(id) = replaced_id {
        if current_relay_id(pool, &owner_key, friend_public_key)
            .await?
            .as_deref()
            != Some(id)
        {
            return Ok(());
        }
        if matches!(cause, OfferCause::Restore(_))
            && relay
                .current
                .as_ref()
                .is_some_and(|current| current.id == id)
        {
            drop(relay);
            return retry_offer(
                &routes,
                &session,
                host.as_ref(),
                friend_public_key,
                &pending,
                id,
            )
            .await;
        }
        relay.superseded.retain(|old| old != id);
    }
    let (id, route_blob) = routes.allocate_relay(&session).await.map_err(|error| {
        let (AllocError::TryAgain(reason) | AllocError::Fatal(reason)) = error;
        format!("allocate relay offer route: {reason}")
    })?;
    if session.token().is_cancelled() {
        routes.retire_relay(id);
        return Err("relay offer stopped with the session".into());
    }
    let route_id = id.to_string();

    let pseudonym = owner_key.clone();
    let friend = friend_public_key.to_string();
    let route_id_for_db = route_id.clone();
    let blob_for_db = route_blob.clone();
    let now = crate::db::timestamp_now();
    // Read the route this replaces and upsert in ONE db_call, so a
    // concurrent offer cannot slip between and leak the id read.
    let stored: Result<Option<String>, String> = db_call(pool, move |conn| {
        let old = relay_id(conn, &pseudonym, &friend)?;
        conn.execute(
            "INSERT INTO strand_relay_volunteered (owner_key, friend_public_key, relay_route_id, relay_route_blob, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(owner_key, friend_public_key) DO UPDATE SET
                 relay_route_id = excluded.relay_route_id,
                 relay_route_blob = excluded.relay_route_blob,
                 created_at = excluded.created_at",
            rusqlite::params![pseudonym, friend, route_id_for_db, blob_for_db, now],
        )?;
        Ok(old)
    })
    .await;
    let old_route_id = match stored {
        Ok(old) => old,
        Err(error) => {
            routes.retire_relay(id);
            return Err(error);
        }
    };
    if let Some(old) =
        old_route_id.filter(|old| *old != route_id && Some(old.as_str()) != replaced_id)
    {
        relay.superseded.push(old);
    }
    relay.current = Some(RelayPublication {
        id: route_id.clone(),
        body: DirectBody::RelayOffer(RelayOffer {
            relay_route_blob: route_blob,
            relay_pseudonym: owner_key,
        }),
        acknowledged: false,
    });
    if matches!(cause, OfferCause::Restore(_)) {
        drop(relay);
        return retry_offer(
            &routes,
            &session,
            host.as_ref(),
            friend_public_key,
            &pending,
            &route_id,
        )
        .await;
    }
    deliver_offer(
        &routes,
        &session.token(),
        host.as_ref(),
        friend_public_key,
        &mut relay,
        &route_id,
    )
    .await
}

async fn retry_offer(
    routes: &Arc<RelayRouteOwner>,
    session: &SessionScope,
    host: &dyn FriendHost,
    friend: &str,
    pending: &PendingRoutes,
    id: &str,
) -> Result<(), String> {
    let stop = session.token();
    loop {
        let Some(result) = stop
            .run_until_cancelled(async {
                let mut relay = pending.lock().await;
                deliver_offer(routes, &stop, host, friend, &mut relay, id).await
            })
            .await
        else {
            return Ok(());
        };
        match result {
            Ok(()) => return Ok(()),
            Err(error) => tracing::debug!(%friend, %error, "relay offer delivery will retry"),
        }
        if stop
            .run_until_cancelled(tokio::time::sleep(OFFER_RETRY_DELAY))
            .await
            .is_none()
        {
            return Ok(());
        }
    }
}

async fn deliver_offer(
    routes: &Arc<RelayRouteOwner>,
    stop: &CancellationToken,
    host: &dyn FriendHost,
    friend: &str,
    relay: &mut RelayRoutes,
    id: &str,
) -> Result<(), String> {
    let Some(current) = relay
        .current
        .as_mut()
        .filter(|current| current.id == id && !current.acknowledged)
    else {
        return Ok(());
    };
    // Architecture §13.2 step 2 — `app_call` so we get a persisted-ack
    // reply. If the friend's pool persist failed (disk full, schema
    // mismatch) we surface the error rather than silently leaving the
    // friend without our route.
    let reply = stop
        .run_until_cancelled(rekindle_transport::operations::dm::send_to_peer_call(
            host,
            friend,
            &current.body,
        ))
        .await
        .ok_or("relay offer acknowledgement unconfirmed: session ended")?
        .map_err(|e| format!("relay offer acknowledgement unconfirmed: {e}"))?;
    match reply.map(|opened| opened.body) {
        Some(DirectBody::RelayOfferAck(RelayOfferAck { ok: true, .. })) => {
            current.acknowledged = true;
            retire_routes(routes, std::mem::take(&mut relay.superseded))
        }
        Some(DirectBody::RelayOfferAck(RelayOfferAck { ok: false, reason })) => {
            Err(if reason.is_empty() {
                "friend rejected RelayOffer".to_string()
            } else {
                format!("friend rejected RelayOffer: {reason}")
            })
        }
        Some(other) => Err(format!(
            "relay offer acknowledgement unconfirmed, unexpected reply: {:?}",
            other.type_id()
        )),
        None => Err("relay offer acknowledgement unconfirmed: no RelayOfferAck".to_string()),
    }
}

/// Revoke a previously volunteered relay (Carol withdraws).
pub async fn revoke_relay(
    state: &Arc<AppState>,
    pool: &Db,
    friend_public_key: &str,
) -> Result<(), String> {
    let owner_key = state_helpers::owner_key_or_default(state);
    if owner_key.is_empty() {
        return Err("no identity".into());
    }
    let routes = state_helpers::own_routes(state).ok_or("own routes unavailable")?;
    let pending = state.relay_offers.pending(&owner_key, friend_public_key);
    let mut relay = pending.lock().await;
    let pseudonym_for_payload = owner_key.clone();
    let pseudonym = owner_key;
    let friend = friend_public_key.to_string();
    // Read the route id and delete in ONE db_call: a SELECT-then-DELETE
    // in two calls can race a concurrent revoke and leak the very id it
    // was about to read.
    let route_id: Option<String> = db_call(pool, move |conn| {
        let existing = relay_id(conn, &pseudonym, &friend)?;
        conn.execute(
            "DELETE FROM strand_relay_volunteered WHERE owner_key = ?1 AND friend_public_key = ?2",
            rusqlite::params![pseudonym, friend],
        )?;
        Ok(existing)
    })
    .await?;

    relay.current = None;
    relay.superseded.extend(route_id);
    retire_routes(&routes, std::mem::take(&mut relay.superseded))?;

    let body = DirectBody::RelayWithdraw(RelayWithdraw {
        relay_pseudonym: pseudonym_for_payload,
    });
    if let Ok(host) = state_helpers::friend_host(state) {
        if let Err(e) = rekindle_transport::operations::dm::send_to_peer(
            host.as_ref(),
            friend_public_key,
            &body,
        )
        .await
        {
            tracing::debug!(to = %friend_public_key, error = %e, "relay notice not sent");
        }
    }
    Ok(())
}

async fn current_relay_id(pool: &Db, owner: &str, friend: &str) -> Result<Option<String>, String> {
    let owner = owner.to_owned();
    let friend = friend.to_owned();
    db_call(pool, move |conn| relay_id(conn, &owner, &friend)).await
}

fn relay_id(
    conn: &rusqlite::Connection,
    owner: &str,
    friend: &str,
) -> rusqlite::Result<Option<String>> {
    conn.query_row(
        "SELECT relay_route_id FROM strand_relay_volunteered \
         WHERE owner_key = ?1 AND friend_public_key = ?2",
        rusqlite::params![owner, friend],
        |row| row.get(0),
    )
    .optional()
}

fn retire_routes(routes: &Arc<RelayRouteOwner>, ids: Vec<String>) -> Result<(), String> {
    let mut invalid = false;
    for id in ids {
        match id.parse::<RouteId>() {
            Ok(id) => routes.retire_relay(id),
            Err(error) => {
                tracing::warn!(%error, "stored relay route id unreadable");
                invalid = true;
            }
        }
    }
    if invalid {
        return Err("relay route retirement unconfirmed: stored route ID unreadable".into());
    }
    Ok(())
}

/// List friends we've volunteered to relay for. Used by the buddy-list
/// context menu to swap "Volunteer to relay" for "Stop relaying" without
/// a server round-trip.
pub async fn list_volunteered_for(state: &Arc<AppState>, pool: &Db) -> Result<Vec<String>, String> {
    let owner_key = state_helpers::owner_key_or_default(state);
    if owner_key.is_empty() {
        return Ok(Vec::new());
    }
    db_call(pool, move |conn| {
        let mut stmt = conn.prepare(
            "SELECT friend_public_key FROM strand_relay_volunteered WHERE owner_key = ?1",
        )?;
        let rows = stmt.query_map(rusqlite::params![owner_key], |row| row.get::<_, String>(0))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
    })
    .await
}
