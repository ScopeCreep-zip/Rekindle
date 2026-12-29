//! The events that bring or change a message, of all four kinds.

use rekindle_types::subscription_events::{ChannelMessageEvent, ConversationRef, GroupDmEvent};

use crate::store::conversation::MessageChange;
use crate::store::fetch::Need;
use crate::store::message::{self, Message};
use crate::store::Store;
use crate::text::Safe;

impl Store {
    pub(super) fn message_event(&mut self, event: &ChannelMessageEvent) -> Vec<Need> {
        let in_channel = ConversationRef::channel;
        match event {
            ChannelMessageEvent::New {
                community, channel, ..
            } => {
                let me = self
                    .community(community)
                    .and_then(|held| held.view.my_pseudonym_key.clone())
                    .unwrap_or_default();
                if let Some(message) = Message::from_event(event, &me) {
                    self.entry(in_channel(community, channel)).put_live(message);
                }
            }
            ChannelMessageEvent::PostAdmissionChanged {
                community,
                stream_id,
                thread,
                row,
                ..
            } => {
                let of = if *thread {
                    ConversationRef::thread(community, stream_id)
                } else {
                    in_channel(community, stream_id)
                };
                self.entry(of).put_live(Message::from((**row).clone()));
            }
            ChannelMessageEvent::Edited {
                community,
                channel,
                message_id,
                body,
                ..
            } => {
                let change = MessageChange::Edited(body.as_deref().map(Safe::block));
                self.change_in(community, channel, message_id, change);
            }
            ChannelMessageEvent::Deleted {
                community,
                channel,
                message_id,
                removed_by,
            } => {
                let change = removed_by
                    .clone()
                    .map_or(MessageChange::Deleted, MessageChange::RemovedBy);
                self.change_in(community, channel, message_id, change);
            }
            ChannelMessageEvent::ChannelHistoryGap {
                community,
                channel,
                place,
                ..
            } => self
                .entry(in_channel(community, channel))
                .put_live(Message::gap(place.clone())),
            ChannelMessageEvent::ChannelHistoryGapClosed {
                community,
                sender_pseudonym,
                ..
            } => {
                for (of, conversation) in &mut self.conversations {
                    if of.community() == Some(community) {
                        conversation.close_gaps(sender_pseudonym);
                    }
                }
            }
            ChannelMessageEvent::ChannelSendStatus {
                community,
                message_id,
                state,
                reason,
                ..
            } => {
                let change = MessageChange::Sent {
                    state: *state,
                    failure: reason.as_deref().map(Safe::line),
                    retry: None,
                };
                // A reply's state names its channel, and its row is in the
                // thread.
                for (of, conversation) in &mut self.conversations {
                    if of.community() == Some(community) {
                        conversation.change_own(message_id, change.clone());
                    }
                }
            }
            ChannelMessageEvent::AttachmentDownloaded {
                community,
                channel,
                attachment_id,
            } => self
                .entry(in_channel(community, channel))
                .file_saved(attachment_id),
            ChannelMessageEvent::DirectMessageReceived {
                peer_key,
                place,
                timestamp,
                body,
                decryption_failed,
                automod_blurred,
                server_message_id,
                reply_to_id,
                is_own,
                ..
            } => {
                let message = Message::direct(
                    place.clone(),
                    message::Direct {
                        id: server_message_id.clone(),
                        author: peer_key.clone(),
                        own: *is_own,
                        at: i64::try_from(*timestamp).unwrap_or(i64::MAX),
                        text: body.as_deref().filter(|_| !decryption_failed),
                        hidden: *automod_blurred,
                        reply_to: reply_to_id.clone(),
                    },
                );
                self.entry(ConversationRef::dm(peer_key)).put_live(message);
            }
            ChannelMessageEvent::DirectMessageSent {
                conversation_id,
                message,
                ..
            } => self
                .entry(ConversationRef::dm(conversation_id))
                .put_live(Message::from((**message).clone())),
            ChannelMessageEvent::DmSendStatus {
                conversation_id,
                client_id,
                state,
                retry,
            } => {
                let change = MessageChange::Sent {
                    state: *state,
                    failure: None,
                    retry: *retry,
                };
                self.entry(ConversationRef::dm(conversation_id))
                    .change_own(client_id, change);
            }
            ChannelMessageEvent::DmHistoryGap {
                peer_key, place, ..
            } => self
                .entry(ConversationRef::dm(peer_key))
                .put_live(Message::gap(place.clone())),
            ChannelMessageEvent::DisappearingTimerChanged {
                context,
                seconds,
                set_by,
                client_id,
                timestamp,
                place,
            } => {
                let row = Message::timer(
                    place.clone(),
                    client_id.clone(),
                    set_by.clone(),
                    *timestamp,
                    *seconds,
                );
                self.entry(context.into()).put_live(row);
            }
            ChannelMessageEvent::MessagesExpired {
                context,
                client_ids,
            } => self.entry(context.into()).expire(client_ids),
            // Which pane comes forward is the client's own business.
            ChannelMessageEvent::ExpressionAssetReady { .. }
            | ChannelMessageEvent::ConversationFocusRequested { .. } => {}
        }
        Vec::new()
    }

    pub(super) fn group_event(&mut self, event: &GroupDmEvent) -> Vec<Need> {
        let of = ConversationRef::group(event.group_id());
        match event {
            GroupDmEvent::Message {
                message_id,
                sender,
                body,
                timestamp,
                place,
                reply_to,
                ..
            } => {
                let message = Message::direct(
                    place.clone(),
                    message::Direct {
                        id: Some(message_id.clone()),
                        author: sender.public_key.clone(),
                        own: false,
                        at: *timestamp,
                        text: Some(body),
                        hidden: false,
                        reply_to: reply_to.clone(),
                    },
                );
                self.entry(of).put_live(message);
            }
            GroupDmEvent::MessageSent { message, .. } => {
                self.entry(of).put_live(Message::from((**message).clone()));
            }
            GroupDmEvent::SendStatus {
                client_id,
                state,
                retry,
                ..
            } => {
                let change = MessageChange::Sent {
                    state: *state,
                    failure: None,
                    retry: *retry,
                };
                self.entry(of).change_own(client_id, change);
            }
            GroupDmEvent::HistoryGap { place, .. } => {
                self.entry(of).put_live(Message::gap(place.clone()));
            }
            GroupDmEvent::Invited { .. }
            | GroupDmEvent::Joined { .. }
            | GroupDmEvent::Left { .. }
            | GroupDmEvent::Renamed { .. } => return vec![Need::Groups],
            GroupDmEvent::KeyRotated { .. } | GroupDmEvent::Lobby { .. } => {}
        }
        Vec::new()
    }

    pub(super) fn change_in(
        &mut self,
        community: &str,
        channel: &str,
        id: &str,
        change: MessageChange,
    ) {
        self.entry(ConversationRef::channel(community, channel))
            .change(id, None, change);
    }
}
