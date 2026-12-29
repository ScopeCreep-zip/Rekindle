//! Typing the Host receives (plan E2.3): a start is published once and
//! lapses in the backend.
//!
//! The state is `rekindle_events::typing::TypingExpiry` on the Host's
//! [`FriendStores`](crate::operations::friend::FriendStores); a start that
//! is news arms one timer, which publishes the stop when the start was
//! not refreshed in time, so no frontend keeps a timer. Keyed by
//! [`ConversationRef`], so E2.6's group typing and E3.4's channel typing
//! (with its own per-start TTL) arrive here too.

use std::time::Duration;

use rekindle_events::typing::Lapse;
use rekindle_types::subscription_events::{ConversationRef, SubscriptionEvent, TypingEvent};

use crate::operations::friend::state::{friend, short_key};
use crate::operations::friend::FriendHost;

/// The longest a channel typing start lasts at the receiver, whatever the
/// sender's `ttlMs` says (plan E3.4 S9: arrival + min(ttl, 10 s)).
pub const CHANNEL_TYPING_TTL_CAP_MS: u64 = 10_000;

/// A channel typing frame from `who`, whom the Host calls `name` (plan
/// E3.4 S9): `ttl_ms` 0 is their stop; any other start lapses at arrival +
/// min(`ttl_ms`, [`CHANNEL_TYPING_TTL_CAP_MS`]) unless it is re-sent.
pub fn channel_frame(
    host: &dyn FriendHost,
    context: ConversationRef,
    who: &str,
    name: String,
    ttl_ms: u32,
) {
    if ttl_ms == 0 {
        stopped(host, &context, who);
    } else {
        let ttl = u64::from(ttl_ms).min(CHANNEL_TYPING_TTL_CAP_MS);
        started(host, context, who, name, ttl);
    }
}

/// The Host's name for a DM or group DM typist `public_key` (plan E3.4
/// S9): the nickname we gave them, else their friend row's name, else
/// their key's short fingerprint. Never empty, never a raw key, never a
/// name from the typing frame itself.
pub fn peer_name(host: &dyn FriendHost, public_key: &str) -> String {
    friend(host, public_key)
        .and_then(|f| {
            (f.nickname.filter(|n| !n.is_empty()))
                .or_else(|| Some(f.display_name).filter(|n| !n.is_empty()))
        })
        .unwrap_or_else(|| short_key(public_key))
}

/// `who`, named `name`, is typing in `context`; the start lapses `ttl_ms`
/// from now unless it is refreshed. Only a new start is published.
pub fn started(
    host: &dyn FriendHost,
    context: ConversationRef,
    who: &str,
    name: String,
    ttl_ms: u64,
) {
    let now = host.clock().now_ms();
    let news = host
        .stores()
        .typing_in
        .lock()
        .start(context.clone(), who.to_string(), now, ttl_ms);
    if !news {
        return;
    }
    host.publish(SubscriptionEvent::Typing(TypingEvent::Started {
        context: context.clone(),
        who: who.to_string(),
        name,
    }));
    watch_lapse(host, context, who.to_string());
}

/// `who` stopped typing in `context` (their stop, or their message
/// arrived). The stop is published when they were typing.
pub fn stopped(host: &dyn FriendHost, context: &ConversationRef, who: &str) {
    if host.stores().typing_in.lock().stop(context, who) {
        host.publish(SubscriptionEvent::Typing(TypingEvent::Stopped {
            context: context.clone(),
            who: who.to_string(),
        }));
    }
}

/// Publish the stop once `who`'s start in `context` lapses; a refresh
/// moves the deadline, and a stop or a lock ends the watch.
fn watch_lapse(host: &dyn FriendHost, context: ConversationRef, who: String) {
    let owned = host.owned();
    host.scope().spawn_or_drop("typing expiry", async move {
        loop {
            let now = owned.clock().now_ms();
            let lapse = owned.stores().typing_in.lock().lapse(&context, &who, now);
            match lapse {
                Lapse::Pending(deadline) => {
                    tokio::time::sleep(Duration::from_millis(deadline.saturating_sub(now))).await;
                }
                Lapse::Ended => {
                    owned.publish(SubscriptionEvent::Typing(TypingEvent::Stopped {
                        context,
                        who,
                    }));
                    return;
                }
                Lapse::Gone => return,
            }
        }
    });
}
