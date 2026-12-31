//! What the user is told about an event. The store takes every event; only
//! some are worth a line in the corner.

use rekindle_types::dto::community::{KeyState, KeyStatus};
use rekindle_types::subscription_events::{
    CallEvent, FriendEvent, GovernanceEvent, GroupDmEvent, MembershipEvent, NotificationEvent,
    SocialEvent, SubscriptionEvent, SystemEvent, WorkspaceEvent,
};

use super::App;
use crate::overlay::toast::Level;
use crate::store::Store;
use crate::text::Safe;
use crate::words::news as words;

impl App {
    pub(super) fn news(&mut self, event: &SubscriptionEvent) {
        // Worded before the store forgets a community that is gone.
        let news = news(event, &self.store);
        let needs = self.store.event(event);
        self.need(needs);
        self.refresh_pages(|page| page.changes_with(event));
        match event {
            SubscriptionEvent::Workspace(WorkspaceEvent::DraftChanged {
                conversation,
                revision,
            }) => {
                let wanted = self.composers.changed(conversation, *revision);
                self.want(wanted);
            }
            SubscriptionEvent::IntentPending {
                review,
                hold_id: None,
            } => self.review(review.clone(), None),
            SubscriptionEvent::IntentPending {
                hold_id: Some(_), ..
            }
            | SubscriptionEvent::IntentSettled { .. } => {
                if let Ok(client) = self.attached.host() {
                    let client = std::sync::Arc::clone(client);
                    self.jobs.held(&client);
                }
            }
            SubscriptionEvent::HeldReviews(reviews) => self.held(reviews.clone()),
            SubscriptionEvent::Membership(MembershipEvent::Forgotten { community, .. }) => {
                self.composers.forget(community);
            }
            SubscriptionEvent::Membership(MembershipEvent::JoinWithdrawn {
                community, op, ..
            }) => {
                self.composers.forget(community);
                // It is told again to each client that connects.
                if !self.withdrawn.insert(op.clone()) {
                    return;
                }
            }
            SubscriptionEvent::System(SystemEvent::SkinChanged { skin }) => self.apply_skin(skin),
            _ => {}
        }
        if let Some((level, text)) = news {
            self.say(level, &text);
        }
    }
}

fn news(event: &SubscriptionEvent, store: &Store) -> Option<(Level, String)> {
    match event {
        SubscriptionEvent::Friend(event) => friend(event, store),
        SubscriptionEvent::Membership(event) => membership(event, store),
        SubscriptionEvent::Governance(GovernanceEvent::KeyStatus { status, .. }) => {
            Some(key_status(status))
        }
        SubscriptionEvent::Social(event) => match event {
            SocialEvent::EventCreated { event, .. } => {
                Some((Level::Info, words::new_event(&event.title)))
            }
            SocialEvent::EventReminder {
                title,
                minutes_until_start,
                ..
            } => Some((
                Level::Warning,
                words::event_soon(title, minutes_until_start),
            )),
            SocialEvent::GameServerAdded { server, .. } => {
                Some((Level::Info, words::new_server(&server.label)))
            }
            _ => None,
        },
        SubscriptionEvent::GroupDm(GroupDmEvent::Invited { .. }) => {
            Some((Level::Info, words::GROUP_INVITE.to_owned()))
        }
        SubscriptionEvent::Call(CallEvent::Incoming { .. }) => {
            Some((Level::Warning, words::CALL.to_owned()))
        }
        SubscriptionEvent::Notification(NotificationEvent::SystemAlert { title, body, .. }) => {
            Some((Level::Warning, format!("{title}: {body}")))
        }
        SubscriptionEvent::System(event) => match event {
            SystemEvent::QuickWipeChanged { armed, shortcut } => {
                let text = match (armed, shortcut) {
                    (true, Some(chord)) => words::wipe_armed_on(chord),
                    (true, None) => words::WIPE_ARMED.to_owned(),
                    (false, _) => words::WIPE_DISARMED.to_owned(),
                };
                Some((Level::Warning, text))
            }
            SystemEvent::RaidDetected {
                joins_in_window, ..
            } => Some((Level::Warning, words::raid(joins_in_window))),
            SystemEvent::AuditChainBroken { .. } => {
                Some((Level::Error, words::AUDIT_BROKEN.to_owned()))
            }
            _ => None,
        },
        _ => None,
    }
}

fn friend(event: &FriendEvent, store: &Store) -> Option<(Level, String)> {
    let named = |key: &str| {
        store.friend(key).map_or_else(
            || rekindle_client::fmt::abbreviate_key(key),
            |friend| friend.shown_name().to_owned(),
        )
    };
    Some(match event {
        FriendEvent::RequestReceived { display_name, .. } => {
            (Level::Info, words::wants_friendship(display_name))
        }
        FriendEvent::Accepted {
            peer_key,
            display_name,
        } => {
            let name = display_name.clone().unwrap_or_else(|| named(peer_key));
            (Level::Done, words::accepted(&name))
        }
        FriendEvent::Rejected { peer_key } => (Level::Warning, words::rejected(&named(peer_key))),
        FriendEvent::Removed { peer_key } => (Level::Info, words::unfriended(&named(peer_key))),
        FriendEvent::IdentityPinMismatch { display_name, .. } => {
            (Level::Error, words::pin_mismatch(display_name))
        }
        FriendEvent::HandshakeFailed { peer_key, reason } => {
            (Level::Warning, words::no_session(&named(peer_key), reason))
        }
        FriendEvent::GameInvite {
            peer_key, server, ..
        } => (Level::Info, words::game_invite(&named(peer_key), server)),
        FriendEvent::CreatorInvited {
            peer_key,
            community_name,
            ..
        } => (
            Level::Info,
            words::found_with(&named(peer_key), community_name),
        ),
        _ => return None,
    })
}

fn membership(event: &MembershipEvent, store: &Store) -> Option<(Level, String)> {
    let named = |community: &str, pseudonym: &str| {
        store.member(community, pseudonym).map_or_else(
            || rekindle_client::fmt::abbreviate_key(pseudonym),
            |member| member.display_name.clone(),
        )
    };
    Some(match event {
        MembershipEvent::Joined {
            community,
            pseudonym,
            display_name,
            ..
        } => {
            let name = display_name
                .clone()
                .unwrap_or_else(|| named(community, pseudonym));
            (Level::Info, words::joined(&name))
        }
        MembershipEvent::Left {
            community,
            pseudonym,
        } => (Level::Info, words::left(&named(community, pseudonym))),
        MembershipEvent::SelfJoined { name, .. } => (Level::Done, words::you_joined(name)),
        MembershipEvent::JoinWithdrawn { reason_text, .. } => (Level::Warning, reason_text.clone()),
        MembershipEvent::JoinRequested { display_name, .. } => {
            (Level::Info, words::asks_to_join(display_name))
        }
        MembershipEvent::Kicked {
            community,
            target_pseudonym,
            removed_by_name,
            reason,
            ..
        }
        | MembershipEvent::Banned {
            community,
            target_pseudonym,
            removed_by_name,
            reason,
            ..
        } => {
            let what = if matches!(event, MembershipEvent::Banned { .. }) {
                words::BANNED
            } else {
                words::REMOVED
            };
            let held = store.community(community);
            let ours = held
                .is_some_and(|held| held.view.my_pseudonym_key.as_ref() == Some(target_pseudonym));
            if !ours {
                let name = named(community, target_pseudonym);
                return Some((Level::Info, words::was(&name, what)));
            }
            let from = held.map_or(words::A_COMMUNITY, |held| held.view.name.as_str());
            let why = reason.as_ref().filter(|why| !why.is_empty());
            let why = why.map(|why| Safe::line(why));
            let text = words::you_were(
                what,
                from,
                removed_by_name.as_deref(),
                why.as_ref().map(Safe::as_str),
            );
            (Level::Warning, text)
        }
        _ => return None,
    })
}

fn key_status(status: &KeyStatus) -> (Level, String) {
    match status.state {
        KeyState::Pending => (Level::Warning, words::KEY_PENDING.to_owned()),
        KeyState::Current => (Level::Info, words::KEY_ARRIVED.to_owned()),
    }
}
