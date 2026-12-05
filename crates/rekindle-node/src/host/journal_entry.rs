//! The Host's one way into its event journal for live events (plan D3.2;
//! E7.15 IV3, decision 51). Every emitter (the friend presence adapter,
//! our own presence, the transport's forwarded gossip, the GUI's
//! emitters through `Host::publish`) journals here, so what only the Host
//! knows about an event is stated once, at this point, and never in each
//! builder: today that is whether a game in a presence observation can be
//! joined, from the Host's own launch check (`launcher::not_joinable`),
//! the same check the friend list's `GameInfoState` carries.

use rekindle_events::SessionJournal;
use rekindle_types::friend::NotJoinableReason;
use rekindle_types::subscription_events::{
    Cursor, GameActivity, SubscriptionEvent, TypingContext, TypingEvent,
};

/// Journal `event` for every subscriber, stated first.
pub(crate) fn publish(journal: &SessionJournal, event: SubscriptionEvent) -> Cursor {
    let removes_indicator = matches!(
        event,
        SubscriptionEvent::Typing(TypingEvent::Stopped {
            context: TypingContext::Channel { .. },
            ..
        })
    );
    let cursor = journal.publish(stated(event));
    if removes_indicator {
        tracing::debug!("channel typing indicator removal published");
    }
    cursor
}

/// Why `game_id` on `server` cannot be joined here, or `None` when "Join
/// Game" can start it. An unknown game has nothing to launch.
pub(crate) fn not_joinable(
    game_id: Option<u32>,
    server: Option<&str>,
) -> Option<NotJoinableReason> {
    let db = rekindle_game_detect::GameDatabase::shared();
    match game_id {
        Some(id) => rekindle_game_detect::launcher::not_joinable(db, id, server),
        None if server.is_none() => Some(NotJoinableReason::NoServer),
        None => Some(NotJoinableReason::CannotLaunch),
    }
}

/// `event` with the Host's `joinable` stated on any game it observes.
fn stated(mut event: SubscriptionEvent) -> SubscriptionEvent {
    let SubscriptionEvent::Presence(presence) = &mut event else {
        return event;
    };
    if let Some(GameActivity::Playing {
        game_id,
        server_address,
        joinable,
        joinable_reason,
        ..
    }) = presence.snapshot_mut().and_then(|s| s.game.as_mut())
    {
        *joinable_reason = not_joinable(*game_id, server_address.as_deref());
        *joinable = joinable_reason.is_none();
    }
    event
}

#[cfg(test)]
#[path = "journal_entry_tests.rs"]
mod tests;
