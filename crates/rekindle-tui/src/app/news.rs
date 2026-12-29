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
            } => {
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
            event => {
                if let Some(Err(error)) = self.theme.on_event(event) {
                    self.say(
                        Level::Warning,
                        &format!("The skin was not applied: {error}"),
                    );
                }
            }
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
                Some((Level::Info, format!("New event: {}", event.title)))
            }
            SocialEvent::EventReminder {
                title,
                minutes_until_start,
                ..
            } => Some((
                Level::Warning,
                format!("{title} starts in {minutes_until_start} minutes"),
            )),
            SocialEvent::GameServerAdded { server, .. } => {
                Some((Level::Info, format!("New game server: {}", server.label)))
            }
            _ => None,
        },
        SubscriptionEvent::GroupDm(GroupDmEvent::Invited { .. }) => Some((
            Level::Info,
            "You were invited to a group. It is under Requests in DMs".to_owned(),
        )),
        SubscriptionEvent::Call(CallEvent::Incoming { .. }) => Some((
            Level::Warning,
            "A call is coming in. Answer it in the desktop app".to_owned(),
        )),
        SubscriptionEvent::Notification(NotificationEvent::SystemAlert { title, body, .. }) => {
            Some((Level::Warning, format!("{title}: {body}")))
        }
        SubscriptionEvent::System(event) => match event {
            SystemEvent::QuickWipeChanged { armed, shortcut } => {
                let text = match (armed, shortcut) {
                    (true, Some(chord)) => {
                        format!("Quick wipe is armed, on {chord} in the desktop app")
                    }
                    (true, None) => "Quick wipe is armed".to_owned(),
                    (false, _) => "Quick wipe is not armed any more".to_owned(),
                };
                Some((Level::Warning, text))
            }
            SystemEvent::RaidDetected {
                joins_in_window, ..
            } => Some((
                Level::Warning,
                format!("{joins_in_window} members joined within moments. This may be a raid"),
            )),
            SystemEvent::AuditChainBroken { .. } => Some((
                Level::Error,
                "This device's audit log was changed or damaged".to_owned(),
            )),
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
            (Level::Info, format!("{display_name} wants to be friends"))
        }
        FriendEvent::Accepted {
            peer_key,
            display_name,
        } => {
            let name = display_name.clone().unwrap_or_else(|| named(peer_key));
            (Level::Done, format!("{name} accepted your friend request"))
        }
        FriendEvent::Rejected { peer_key } => (
            Level::Warning,
            format!("{} refused your friend request", named(peer_key)),
        ),
        FriendEvent::Removed { peer_key } => (
            Level::Info,
            format!("{} is no longer your friend", named(peer_key)),
        ),
        FriendEvent::IdentityPinMismatch { display_name, .. } => (
            Level::Error,
            format!(
                "{display_name}'s keys are not signed by the identity you know. Nothing was \
                 sent; compare your safety numbers"
            ),
        ),
        FriendEvent::HandshakeFailed { peer_key, reason } => (
            Level::Warning,
            format!("No secure session with {}: {reason}", named(peer_key)),
        ),
        FriendEvent::GameInvite {
            peer_key, server, ..
        } => (
            Level::Info,
            format!("{} invites you to play on {server}", named(peer_key)),
        ),
        FriendEvent::CreatorInvited {
            peer_key,
            community_name,
            ..
        } => (
            Level::Info,
            format!(
                "{} asks you to found {community_name} with them",
                named(peer_key)
            ),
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
            (Level::Info, format!("{name} joined"))
        }
        MembershipEvent::Left {
            community,
            pseudonym,
        } => (Level::Info, format!("{} left", named(community, pseudonym))),
        MembershipEvent::SelfJoined { name, .. } => (Level::Done, format!("You joined {name}")),
        MembershipEvent::JoinWithdrawn { reason_text, .. } => (Level::Warning, reason_text.clone()),
        MembershipEvent::JoinRequested { display_name, .. } => {
            (Level::Info, format!("{display_name} asks to join"))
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
                "banned"
            } else {
                "removed"
            };
            let held = store.community(community);
            let ours = held
                .is_some_and(|held| held.view.my_pseudonym_key.as_ref() == Some(target_pseudonym));
            if !ours {
                let name = named(community, target_pseudonym);
                return Some((Level::Info, format!("{name} was {what}")));
            }
            let mut text = format!(
                "You were {what} from {}",
                held.map_or("a community", |held| held.view.name.as_str())
            );
            if let Some(by) = removed_by_name {
                text.push_str(&format!(" by {by}"));
            }
            if let Some(why) = reason.as_ref().filter(|why| !why.is_empty()) {
                text.push_str(&format!(": {}", Safe::line(why).as_str()));
            }
            (Level::Warning, text)
        }
        _ => return None,
    })
}

fn key_status(status: &KeyStatus) -> (Level, String) {
    match status.state {
        KeyState::Pending => (
            Level::Warning,
            "Waiting for the community key from a member who has it".to_owned(),
        ),
        KeyState::Current => (Level::Info, "The community key arrived".to_owned()),
    }
}
