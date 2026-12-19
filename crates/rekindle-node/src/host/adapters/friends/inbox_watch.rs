//! The Host's watches on our open invites' request inboxes (plan E2.5,
//! D17): a lease per inbox, watched on the one-time writer's subkey, held
//! while the invite is `pending` and re-watched at unlock. A change is
//! opened as any inbound 1:1 frame (`operations::friend::inbox::received`).
//! Our open requests' reply inboxes (plan RV2) are held in their own map
//! from their creation, watched only once their slot is stored
//! ([`arm_reply`]: Veilid refuses a watch on a node that holds no copy,
//! `storage_manager/watch_value.rs`), re-held at unlock and released when
//! the request settles ([`rewatch_open_requests`]); what lands there is
//! opened by
//! `inbox::received_reply`. Our friend code's request inbox (plan RV2e) is
//! held in a third map, reopened at unlock; what lands there is opened by
//! `inbox::received_reply` too, and the slot rolled (`code_inbox::landed`).

use rekindle_records::port::OpenIntent;
use std::sync::Arc;

use rekindle_records::lease::LeaseId;
use rekindle_records::port::RecordPort;
use rekindle_transport::operations::friend::{inbox, FriendHost};
use rekindle_types::dht_layout::request_inbox;

use super::HostFriends;

/// Hold `lease` on the inbox `record_key` and watch its writer's subkey.
pub(super) async fn hold(
    host: &HostFriends,
    pool: &Arc<dyn RecordPort>,
    record_key: &str,
    lease: LeaseId,
) {
    hold_in(
        host,
        &host.ctx().friend_watches.inboxes,
        pool,
        record_key,
        lease,
        InboxKind::Invite,
    )
    .await;
}

/// Our request's reply inbox held on `lease` (plan RV2), and whether its
/// watch was asked for on that lease ([`arm_reply`]).
#[derive(Debug, Clone, Copy)]
pub struct ReplyHold {
    lease: LeaseId,
    armed: bool,
    /// When the hold was taken, by the Host's clock (ms): the arm's log
    /// lines measure from it.
    held_at_ms: u64,
}

/// Hold `lease` on our request's reply inbox `record_key`, unwatched until
/// its slot is stored ([`arm_reply`], plan RV2).
pub(super) async fn hold_reply(
    host: &HostFriends,
    pool: &Arc<dyn RecordPort>,
    record_key: &str,
    lease: LeaseId,
) {
    let hold = ReplyHold {
        lease,
        armed: false,
        held_at_ms: host.clock().now_ms(),
    };
    let previous = (host.ctx().friend_watches.replies.lock()).insert(record_key.to_owned(), hold);
    if let Some(previous) = previous.filter(|p| p.lease != lease) {
        pool.release(previous.lease).await;
    }
}

/// Our reply inbox `record_key`'s slot is stored: watch its writer's
/// subkey and read it once, once per hold (plan RV2). Both a request's
/// attempt and an unlock reach here through `inbox::store_reply_slot`.
pub(super) async fn arm_reply(host: &HostFriends, record_key: &str) {
    let (lease, held_at_ms) = {
        let mut held = host.ctx().friend_watches.replies.lock();
        match held.get_mut(record_key) {
            Some(hold) if !hold.armed => {
                hold.armed = true;
                (hold.lease, hold.held_at_ms)
            }
            _ => return,
        }
    };
    let Some(pool) = host.node().ok().and_then(|node| node.records()) else {
        return;
    };
    watch_and_read(host, &pool, record_key, lease, InboxKind::Reply, held_at_ms).await;
}

/// Hold `lease` on our friend code's request inbox `record_key` and watch
/// its writer's subkey (plan RV2e).
pub(super) async fn hold_code(
    host: &HostFriends,
    pool: &Arc<dyn RecordPort>,
    record_key: &str,
    lease: LeaseId,
) {
    hold_in(
        host,
        &host.ctx().friend_watches.codes,
        pool,
        record_key,
        lease,
        InboxKind::Code,
    )
    .await;
}

/// Stop watching our friend code's inbox `record_key` (rolled).
pub(super) async fn release_code(host: &HostFriends, record_key: &str) {
    let lease = host.ctx().friend_watches.codes.lock().remove(record_key);
    let pool = host.node().ok().and_then(|node| node.records());
    if let (Some(lease), Some(pool)) = (lease, pool) {
        pool.release(lease).await;
    }
}

#[derive(Clone, Copy)]
enum InboxKind {
    Invite,
    Reply,
    Code,
}

impl InboxKind {
    fn label(self) -> &'static str {
        match self {
            Self::Invite => "invite",
            Self::Reply => "reply",
            Self::Code => "code",
        }
    }

    async fn open(self, host: &HostFriends, value: &[u8]) {
        match self {
            Self::Invite => inbox::received(host, value).await,
            Self::Reply | Self::Code => inbox::received_reply(host, value).await,
        }
    }

    async fn roll_if_code(self, host: &HostFriends, key: &str) {
        if matches!(self, Self::Code) {
            roll_code(host, key).await;
        }
    }
}

async fn hold_in(
    host: &HostFriends,
    map: &parking_lot::Mutex<std::collections::BTreeMap<String, LeaseId>>,
    pool: &Arc<dyn RecordPort>,
    record_key: &str,
    lease: LeaseId,
    kind: InboxKind,
) {
    let previous = map.lock().insert(record_key.to_string(), lease);
    if let Some(previous) = previous.filter(|p| *p != lease) {
        pool.release(previous).await;
    }
    watch_and_read(host, pool, record_key, lease, kind, host.clock().now_ms()).await;
}

/// Watch the inbox `record_key`'s writer's subkey on `lease`, then read it
/// once. Each step logs its outcome and the ms since the hold was taken at
/// `held_at_ms` (debug, categorical): the port reports only whether the
/// watch was asked, not whether Veilid's reconcile has established it.
async fn watch_and_read(
    host: &HostFriends,
    pool: &Arc<dyn RecordPort>,
    record_key: &str,
    lease: LeaseId,
    kind: InboxKind,
    held_at_ms: u64,
) {
    let watched = pool.watch(lease, &[request_inbox::REQUEST]).await;
    let since_hold_ms = host.clock().now_ms().saturating_sub(held_at_ms);
    let outcome = if watched.is_ok() { "ok" } else { "error" };
    tracing::debug!(
        inbox = kind.label(),
        outcome,
        since_hold_ms,
        "inbox watch call returned"
    );
    if let Err(e) = watched {
        tracing::warn!(error = %e, "request inbox not watched");
    }

    // The watch reports changes, not a snapshot. A write while this
    // device was away remains in the record, so read once on this hold.
    let host = host.clone();
    let key = record_key.to_owned();
    let scope = host.scope();
    scope.spawn_or_drop("catch up invite inbox", async move {
        let value = read(&host, lease).await;
        let since_hold_ms = host.clock().now_ms().saturating_sub(held_at_ms);
        let found = if value.is_some() {
            "value present"
        } else {
            "empty"
        };
        tracing::debug!(
            inbox = kind.label(),
            found,
            since_hold_ms,
            "inbox read once"
        );
        if let Some(value) = value {
            kind.open(&host, &value).await;
            kind.roll_if_code(&host, &key).await;
        }
    });
}

/// Stop watching the inbox `record_key`: releasing its lease closes the
/// record, which ends its watch.
pub(super) async fn release(host: &HostFriends, record_key: &str) {
    let lease = host.ctx().friend_watches.inboxes.lock().remove(record_key);
    let pool = host.node().ok().and_then(|node| node.records());
    if let (Some(lease), Some(pool)) = (lease, pool) {
        pool.release(lease).await;
    }
}

/// Watch every pending invite's inbox again (an unlock).
pub(super) async fn rewatch_pending(host: &HostFriends) {
    let (Ok(owner), Ok(db)) = (host.ctx().require_owner(), host.ctx().db.current()) else {
        return;
    };
    let keys = db
        .call(move |conn| rekindle_db::repo::outgoing_invites::pending_inboxes(conn, &owner))
        .await;
    let (Ok(keys), Some(pool)) = (keys, host.node().ok().and_then(|node| node.records())) else {
        return;
    };
    for key in keys {
        match pool.acquire(&key, None, OpenIntent::Hold).await {
            Ok(lease) => hold(host, &pool, &key, lease).await,
            Err(e) => tracing::warn!(error = %e, "invite inbox not reopened"),
        }
    }
    let owner = host.ctx().require_owner();
    let code = match owner {
        Ok(owner) => db
            .call(move |conn| rekindle_db::repo::outgoing_invites::code_inbox_key(conn, &owner))
            .await
            .ok()
            .flatten(),
        Err(_) => None,
    };
    if let Some(key) = code {
        match pool.acquire(&key, None, OpenIntent::Hold).await {
            Ok(lease) => hold_code(host, &pool, &key, lease).await,
            Err(e) => tracing::warn!(error = %e, "friend code inbox not reopened"),
        }
    }
}

/// Hold exactly our open requests' reply inboxes (plan RV2): one not held
/// is reopened (an unlock), and one whose request settled is released and
/// its owner keypair forgotten. A reopened inbox is watched at once when
/// its request's row landed or settled, which stored its slot first;
/// otherwise its slot is written here, in the unlock's scope, a few at a
/// time, and watched once stored (`inbox::store_reply_slot`). A slot not
/// stored is left to the row's next attempt.
pub(super) async fn rewatch_open_requests(host: &HostFriends) {
    let (Ok(owner), Ok(db)) = (host.ctx().require_owner(), host.ctx().db.current()) else {
        return;
    };
    let open = owner.clone();
    let keys = db
        .call(move |conn| rekindle_db::repo::friends::reply_inboxes(conn, &open))
        .await;
    let (Ok(keys), Some(pool)) = (keys, host.node().ok().and_then(|node| node.records())) else {
        return;
    };
    let settled: Vec<(String, ReplyHold)> = {
        let mut held = host.ctx().friend_watches.replies.lock();
        let gone: Vec<String> = held.keys().filter(|k| !keys.contains(k)).cloned().collect();
        gone.into_iter()
            .filter_map(|k| held.remove(&k).map(|hold| (k, hold)))
            .collect()
    };
    for (key, hold) in settled {
        pool.release(hold.lease).await;
        host.forget_inbox_owner(&key);
    }
    let mut reopened = Vec::new();
    for key in keys {
        if host.ctx().friend_watches.replies.lock().contains_key(&key) {
            continue;
        }
        match pool.acquire(&key, None, OpenIntent::Hold).await {
            Ok(lease) => {
                hold_reply(host, &pool, &key, lease).await;
                reopened.push(key);
            }
            Err(e) => tracing::warn!(error = %e, "reply inbox not reopened"),
        }
    }
    if reopened.is_empty() {
        return;
    }
    let unlanded = db
        .call(move |conn| rekindle_db::repo::friends::unlanded_reply_inboxes(conn, &owner))
        .await;
    let unlanded = match unlanded {
        Ok(unlanded) => unlanded,
        Err(e) => {
            // Each row's next attempt stores its slot and arms its inbox.
            tracing::warn!(error = %e, "reopened reply inboxes left to their rows");
            return;
        }
    };
    let (unstored, stored): (Vec<String>, Vec<String>) =
        reopened.into_iter().partition(|k| unlanded.contains(k));
    for key in stored {
        arm_reply(host, &key).await;
    }
    if unstored.is_empty() {
        return;
    }
    let writer = host.clone();
    host.scope()
        .spawn_or_drop("store reopened reply slots", async move {
            use futures::StreamExt as _;
            // Leave room for the unlock's foreground reads, as
            // `prekeys::own::publish_later` does.
            let limit = rekindle_types::config::APP_DHT_CONCURRENCY
                .saturating_sub(2)
                .max(1) as usize;
            futures::stream::iter(unstored)
                .for_each_concurrent(limit, |key| {
                    let host = writer.clone();
                    async move {
                        let slot = inbox::store_reply_slot(&host, &key).await;
                        let stored = slot == inbox::ReplySlot::Stored;
                        tracing::debug!(stored, "reopened reply slot written");
                    }
                })
                .await;
        });
}

impl HostFriends {
    /// A watched record changed: when it is one of our invites' inboxes,
    /// open what its writer wrote; whether it was. `value` is the inline
    /// value of the first changed subkey.
    pub fn request_inbox_change(
        &self,
        record_key: &str,
        subkeys: &[u32],
        value: Option<&[u8]>,
    ) -> bool {
        let invite = self
            .ctx()
            .friend_watches
            .inboxes
            .lock()
            .get(record_key)
            .copied();
        let reply = self
            .ctx()
            .friend_watches
            .replies
            .lock()
            .get(record_key)
            .map(|hold| hold.lease);
        let code = self
            .ctx()
            .friend_watches
            .codes
            .lock()
            .get(record_key)
            .copied();
        // A code's request is a first contact's durable copy, as a reply is.
        let (lease, kind) = match (invite, reply, code) {
            (Some(lease), _, _) => (lease, InboxKind::Invite),
            (None, reply, Some(code)) => (reply.unwrap_or(code), InboxKind::Code),
            (None, Some(lease), None) => (lease, InboxKind::Reply),
            (None, None, None) => return false,
        };
        let key = record_key.to_owned();
        if !subkeys.contains(&request_inbox::REQUEST) {
            return true;
        }
        let inline = (subkeys.first() == Some(&request_inbox::REQUEST))
            .then(|| value.map(<[u8]>::to_vec))
            .flatten();
        let host = self.clone();
        self.scope()
            .spawn_or_drop("open invite inbox request", async move {
                // The carried value first; the network read always runs, so
                // Veilid's report mark clears (`ValueChange`'s contract), and
                // a newer request it finds is handled too.
                if let Some(value) = &inline {
                    kind.open(&host, value).await;
                }
                if let Some(value) = read(&host, lease).await {
                    if inline.as_ref() != Some(&value) {
                        kind.open(&host, &value).await;
                    }
                }
                // The notification says its slot took a write; the
                // next redeemer of a reusable code needs a new slot.
                kind.roll_if_code(&host, &key).await;
            });
        true
    }
}

/// How long a paced or missed code-slot roll waits before it is attempted
/// again (plan RV2e).
pub(crate) const CODE_ROLL_RETRY: std::time::Duration = std::time::Duration::from_hours(1);

/// Roll our code's slot `slot` that took a write, within the roll budget;
/// a paced or missed roll is attempted again after [`CODE_ROLL_RETRY`],
/// in the unlock's scope (the lock ends it).
async fn roll_code(host: &HostFriends, slot: &str) {
    use rekindle_transport::operations::friend::code_inbox::{landed, CodeRoll};
    loop {
        if landed(host, slot, || host.spend_code_roll()).await == CodeRoll::Done {
            return;
        }
        tokio::time::sleep(CODE_ROLL_RETRY).await;
    }
}

async fn read(host: &HostFriends, lease: LeaseId) -> Option<Vec<u8>> {
    let pool = host.node().ok()?.records()?;
    match pool.get(lease, request_inbox::REQUEST, true).await {
        Ok(value) => value.map(|v| v.data),
        Err(e) => {
            tracing::debug!(error = %e, "invite inbox request not read");
            None
        }
    }
}
