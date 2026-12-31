//! What each event changes in the store, and what it makes necessary.

mod messages;

use rekindle_types::subscription_events::{
    ConversationRef, FriendEvent, GovernanceEvent, MembershipEvent, NetworkEvent, OwnRouteOutage,
    PresenceEvent, SocialEvent, SubscriptionEvent, SystemEvent, TypingEvent, VoiceEvent,
    VoiceParticipant, WorkspaceEvent,
};

use super::conversation::{Loaded, MessageChange};
use super::fetch::Need;
use super::message::Message;
use super::{InVoice, Store};

impl Store {
    /// Take an event. Returns what it makes necessary.
    #[must_use]
    pub fn event(&mut self, event: &SubscriptionEvent) -> Vec<Need> {
        match event {
            SubscriptionEvent::ChannelMessage(event) => self.message_event(event),
            SubscriptionEvent::Typing(event) => {
                self.typing_event(event);
                Vec::new()
            }
            SubscriptionEvent::Presence(event) => self.presence_event(event),
            SubscriptionEvent::Membership(event) => self.membership_event(event),
            SubscriptionEvent::Friend(event) => friend_event(event),
            SubscriptionEvent::GroupDm(event) => self.group_event(event),
            SubscriptionEvent::Voice(event) => {
                self.voice_event(event);
                Vec::new()
            }
            SubscriptionEvent::Governance(event) => governance_event(event),
            SubscriptionEvent::Social(event) => self.social_event(event),
            SubscriptionEvent::Network(event) => {
                self.network_event(event);
                Vec::new()
            }
            SubscriptionEvent::UnreadChanged(count) => {
                self.count(count.clone());
                Vec::new()
            }
            SubscriptionEvent::Workspace(event) => match event {
                WorkspaceEvent::SessionListStale => vec![Need::Sessions],
                WorkspaceEvent::ThreadFollowChanged { .. } => {
                    vec![Need::Followed(None), Need::Unread]
                }
                // The attachment and the composers take these.
                WorkspaceEvent::SessionChanged { .. } | WorkspaceEvent::DraftChanged { .. } => {
                    Vec::new()
                }
            },
            SubscriptionEvent::System(SystemEvent::ActivityAppended { entries }) => {
                self.take_activity(entries.clone());
                Vec::new()
            }
            // Shown as they come, and kept by nobody here.
            SubscriptionEvent::Crypto(_)
            | SubscriptionEvent::Call(_)
            | SubscriptionEvent::Notification(_)
            | SubscriptionEvent::System(_)
            | SubscriptionEvent::Transfer(_)
            | SubscriptionEvent::IntentPending { .. }
            | SubscriptionEvent::HeldReviews(_)
            | SubscriptionEvent::IntentSettled { .. } => Vec::new(),
        }
    }

    fn typing_event(&mut self, event: &TypingEvent) {
        let (who, name) = match event {
            TypingEvent::Started { who, name, .. } => (who, Some(name.as_str())),
            TypingEvent::Stopped { who, .. } => (who, None),
        };
        self.entry(event.context().clone())
            .set_typing(who.clone(), name);
    }

    fn presence_event(&mut self, event: &PresenceEvent) -> Vec<Need> {
        match event {
            PresenceEvent::CommunityMemberChanged {
                community,
                pseudonym,
                snapshot,
            } => {
                let status = snapshot.status.clone();
                let Some(member) = self.community_mut(community).and_then(|held| {
                    held.members
                        .iter_mut()
                        .find(|member| member.pseudonym_key == *pseudonym)
                }) else {
                    return Vec::new();
                };
                // The Host groups members by whether they are here, so a
                // change between here and away from here is asked for.
                let was_here = member.status != "offline";
                if let Some(status) = status {
                    member.status = status;
                }
                if was_here == (member.status != "offline") {
                    return Vec::new();
                }
                vec![Need::Members(community.clone())]
            }
            PresenceEvent::FriendChanged { .. } => vec![Need::Friends],
            PresenceEvent::SelfProfileChanged { .. } => vec![Need::Me],
            PresenceEvent::SelfChanged { .. } => Vec::new(),
        }
    }

    fn membership_event(&mut self, event: &MembershipEvent) -> Vec<Need> {
        match event {
            MembershipEvent::Forgotten { community, .. }
            | MembershipEvent::JoinWithdrawn { community, .. } => {
                if let Some(held) = &mut self.communities {
                    held.retain(|held| held.view.id != *community);
                }
                self.conversations
                    .retain(|of, _| of.community() != Some(community));
                self.followed
                    .retain(|thread| thread.community != *community);
                Vec::new()
            }
            MembershipEvent::SelfJoined { .. } => vec![Need::Communities],
            // One of these may be about us.
            MembershipEvent::Kicked { community, .. }
            | MembershipEvent::Banned { community, .. }
            | MembershipEvent::TimeoutStatusChanged { community, .. }
            | MembershipEvent::RolesChanged { community, .. } => {
                vec![Need::Communities, Need::Members(community.clone())]
            }
            MembershipEvent::Joined { community, .. }
            | MembershipEvent::MemberDiscovered { community, .. }
            | MembershipEvent::MembersRefreshed { community }
            | MembershipEvent::MemberCardChanged { community, .. }
            | MembershipEvent::Left { community, .. }
            | MembershipEvent::Removed { community, .. } => {
                vec![Need::Members(community.clone())]
            }
            MembershipEvent::JoinRequested { .. }
            | MembershipEvent::JoinProgress { .. }
            | MembershipEvent::Unbanned { .. }
            | MembershipEvent::TimedOut { .. }
            | MembershipEvent::TimeoutRemoved { .. }
            | MembershipEvent::OnboardingCompleted { .. }
            | MembershipEvent::OnboardingAnswersSubmitted { .. } => Vec::new(),
        }
    }

    fn social_event(&mut self, event: &SocialEvent) -> Vec<Need> {
        match event {
            SocialEvent::ReactionAdded {
                community,
                channel,
                message_id,
                emoji,
                reactor_pseudonym,
            }
            | SocialEvent::ReactionRemoved {
                community,
                channel,
                message_id,
                emoji,
                reactor_pseudonym,
            } => {
                let change = MessageChange::Reacted {
                    emoji: emoji.clone(),
                    who: reactor_pseudonym.clone(),
                    added: matches!(event, SocialEvent::ReactionAdded { .. }),
                };
                self.change_in(community, channel, message_id, change);
            }
            SocialEvent::MessagePinned {
                community,
                channel,
                message_id,
                ..
            } => self.change_in(community, channel, message_id, MessageChange::Pinned(true)),
            SocialEvent::MessageUnpinned {
                community,
                channel,
                message_id,
            } => self.change_in(community, channel, message_id, MessageChange::Pinned(false)),
            // Its new state is in the channel's history and nowhere else.
            SocialEvent::PollChanged {
                community, channel, ..
            } => {
                let of = ConversationRef::channel(community, channel);
                let held = self.conversations.get(&of);
                if held.is_some_and(|held| *held.loaded() != Loaded::Nothing) {
                    return vec![Need::Page(of, None)];
                }
            }
            SocialEvent::ThreadCreated { community, thread } => {
                if let Some(held) = self.community_mut(community) {
                    held.threads.insert(thread.id.clone(), (**thread).clone());
                }
            }
            SocialEvent::ThreadMessagePosted {
                community,
                thread_id,
                message_id,
                sender_pseudonym,
                place,
                timestamp,
                body,
                ..
            } => {
                let mut own = false;
                if let Some(held) = self.community_mut(community) {
                    own = held.view.my_pseudonym_key.as_ref() == Some(sender_pseudonym);
                    if let Some(thread) = held.threads.get_mut(thread_id) {
                        thread.message_count = thread.message_count.saturating_add(1);
                        thread.last_message_at = thread.last_message_at.max(*timestamp);
                    }
                }
                let author = sender_pseudonym.clone();
                let reply = Message::reply(place.clone(), message_id.clone(), author, own, body);
                self.entry(ConversationRef::thread(community, thread_id))
                    .put_live(reply);
                // The list is ordered by the last reply.
                if self
                    .followed
                    .iter()
                    .any(|held| held.thread_id == *thread_id)
                {
                    return vec![Need::Followed(None)];
                }
            }
            SocialEvent::ThreadArchiveChanged {
                community,
                thread_id,
                archived,
            } => {
                let thread = self
                    .community_mut(community)
                    .and_then(|held| held.threads.get_mut(thread_id));
                if let Some(thread) = thread {
                    thread.archived = *archived;
                }
            }
            // Pages ask for these when they are shown.
            SocialEvent::EventCreated { .. }
            | SocialEvent::EventUpdated { .. }
            | SocialEvent::EventDeleted { .. }
            | SocialEvent::EventRsvpChanged { .. }
            | SocialEvent::EventReminder { .. }
            | SocialEvent::GameServerAdded { .. }
            | SocialEvent::GameServerRemoved { .. } => {}
        }
        Vec::new()
    }

    fn voice_event(&mut self, event: &VoiceEvent) {
        let Some(scope) = event.scope() else {
            return;
        };
        let me = scope
            .community()
            .and_then(|key| self.community(key))
            .and_then(|held| held.view.my_pseudonym_key.clone());
        let room = self
            .rooms
            .entry(scope.session_key().to_owned())
            .or_default();
        match event {
            VoiceEvent::Joined {
                pseudonym,
                display_name,
                ..
            } => {
                room.participants
                    .retain(|held| held.pseudonym_key != *pseudonym);
                room.participants.push(VoiceParticipant {
                    pseudonym_key: pseudonym.clone(),
                    display_name: display_name.clone(),
                });
            }
            VoiceEvent::Left { pseudonym, scope } => {
                room.participants
                    .retain(|held| held.pseudonym_key != *pseudonym);
                // Whoever comes back is told of again as they are then.
                for held in [&mut room.speaking, &mut room.muted, &mut room.deafened] {
                    set(held, pseudonym, false);
                }
                room.levels.remove(pseudonym);
                let here = self
                    .in_voice
                    .as_ref()
                    .is_some_and(|held| held.scope == *scope);
                if here && me.as_ref() == Some(pseudonym) {
                    self.in_voice = None;
                }
            }
            VoiceEvent::RosterUpdated { participants, .. } => {
                room.participants.clone_from(participants);
            }
            VoiceEvent::SpeakingChanged {
                pseudonym,
                speaking,
                ..
            } => {
                set(&mut room.speaking, pseudonym, *speaking);
                if !speaking {
                    room.levels.remove(pseudonym);
                }
            }
            VoiceEvent::LevelChanged {
                pseudonym, level, ..
            } => {
                room.levels.insert(pseudonym.clone(), *level);
            }
            VoiceEvent::MuteChanged {
                target_pseudonym,
                muted,
                ..
            } => set(&mut room.muted, target_pseudonym, *muted),
            VoiceEvent::DeafenChanged {
                target_pseudonym,
                deafened,
                ..
            } => set(&mut room.deafened, target_pseudonym, *deafened),
            // Joining from here is known from its answer, with the same room.
            VoiceEvent::LocalJoined { scope, .. } => {
                let known = self
                    .in_voice
                    .as_ref()
                    .is_some_and(|held| held.scope == *scope);
                if !known {
                    self.in_voice = Some(InVoice {
                        scope: scope.clone(),
                        muted: false,
                        deafened: false,
                    });
                }
            }
            VoiceEvent::ModeChanged { .. }
            | VoiceEvent::JoinHandshake { .. }
            | VoiceEvent::PeerConfirmed { .. }
            | VoiceEvent::MediaReady { .. }
            | VoiceEvent::StageUpdated { .. }
            | VoiceEvent::SpeakRequested { .. }
            | VoiceEvent::SpeakResponded { .. }
            | VoiceEvent::SoundboardPlayed { .. }
            | VoiceEvent::DeviceChanged { .. }
            | VoiceEvent::PacketsDropped { .. }
            | VoiceEvent::ConnectionQuality { .. } => {}
        }
    }

    fn network_event(&mut self, event: &NetworkEvent) {
        match event {
            NetworkEvent::AttachmentChanged { is_attached, .. } => {
                self.network.attached = *is_attached;
            }
            NetworkEvent::Strength { bars } => self.network.bars = *bars,
            NetworkEvent::RoutePaused { .. } => self.network.paused = true,
            NetworkEvent::RouteResumed {} => self.network.paused = false,
            NetworkEvent::OwnRouteDown {
                class,
                since_ms,
                reason,
            } => {
                *self.network.down.entry(*class) = Some(OwnRouteOutage {
                    since_ms: *since_ms,
                    reason: reason.clone(),
                });
            }
            NetworkEvent::OwnRouteUp { class } => *self.network.down.entry(*class) = None,
            NetworkEvent::OwnRecordsChanged { .. }
            | NetworkEvent::LocalRoutesDied { .. }
            | NetworkEvent::RouteDeathsAboveBaseline { .. }
            | NetworkEvent::RemoteRoutesDied { .. }
            | NetworkEvent::ValueChanged { .. } => {}
        }
    }
}

/// Every friend row is the Host's, so a change to one is read again.
fn friend_event(event: &FriendEvent) -> Vec<Need> {
    match event {
        FriendEvent::RequestReceived { .. } => vec![Need::Requests],
        FriendEvent::GameInvite { .. }
        | FriendEvent::CreatorInvited { .. }
        | FriendEvent::CreatorInviteWithdrawn { .. }
        | FriendEvent::CoCreatorStatus { .. }
        | FriendEvent::CoCreationFinished { .. } => Vec::new(),
        FriendEvent::RequestAcknowledged { .. }
        | FriendEvent::Accepted { .. }
        | FriendEvent::Rejected { .. }
        | FriendEvent::Added { .. }
        | FriendEvent::Removed { .. }
        | FriendEvent::RemoveAcknowledged { .. }
        | FriendEvent::ProfileKeyRotated { .. }
        | FriendEvent::NicknameChanged { .. }
        | FriendEvent::DisplayNameChanged { .. }
        | FriendEvent::BioChanged { .. }
        | FriendEvent::GroupChanged { .. }
        | FriendEvent::KeyChanged { .. }
        | FriendEvent::HandshakeFailed { .. }
        | FriendEvent::HandshakeRetrying { .. }
        | FriendEvent::Reachability { .. }
        | FriendEvent::IdentityPinMismatch { .. }
        | FriendEvent::IdentityPinRestored { .. }
        | FriendEvent::VerificationChanged { .. }
        | FriendEvent::BlockChanged { .. } => vec![Need::Friends, Need::Requests],
    }
}

/// A community's view holds its channels, roles and what we may do, so a
/// change to any of them is read again whole.
fn governance_event(event: &GovernanceEvent) -> Vec<Need> {
    match event {
        GovernanceEvent::MetadataChanged { .. }
        | GovernanceEvent::ChannelsChanged { .. }
        | GovernanceEvent::RolesChanged { .. }
        | GovernanceEvent::ChannelPermissionsChanged { .. }
        | GovernanceEvent::EffectivePermissionsChanged { .. }
        | GovernanceEvent::KeyStatus { .. }
        | GovernanceEvent::CatchUp { .. }
        | GovernanceEvent::OpPublication { .. } => vec![Need::Communities],
        GovernanceEvent::GovernanceRebuilt { community } => {
            vec![Need::Communities, Need::Members(community.clone())]
        }
        GovernanceEvent::SegmentsChanged { .. }
        | GovernanceEvent::BansChanged { .. }
        | GovernanceEvent::ExpressionsChanged { .. }
        | GovernanceEvent::InviteCreated { .. }
        | GovernanceEvent::InviteUsed { .. }
        | GovernanceEvent::InviteRevoked { .. }
        | GovernanceEvent::InviteExpired { .. }
        | GovernanceEvent::InviteJoinInboxChanged { .. }
        | GovernanceEvent::GovernanceOpQuarantined { .. }
        | GovernanceEvent::CheckpointSnapshotMismatch { .. }
        | GovernanceEvent::CommunitySuccessorOffered { .. }
        | GovernanceEvent::SuccessorLinkRequested { .. } => Vec::new(),
    }
}

fn set(names: &mut Vec<String>, name: &str, there: bool) {
    names.retain(|held| held != name);
    if there {
        names.push(name.to_owned());
    }
}
