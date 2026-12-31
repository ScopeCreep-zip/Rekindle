//! Channel commands.

use rekindle_ipc::protocol::{
    community::channels, community::messages, ChannelMessageRequest, ChannelRequest,
};
use rekindle_ipc::protocol::{
    community::pins, community::rich, CommunityRequest, IpcRequest, PinRequest, RichRequest,
};

use crate::channel_message;
use crate::cli::ChannelCmd;
use crate::helpers;
use crate::history_page;
use crate::output::OutputMode;
use crate::output::{format, table};
use rekindle_client::DaemonClient;
use rekindle_types::dto::channel_message::ChannelMessageView;

pub async fn dispatch(
    cmd: &ChannelCmd,
    client: &DaemonClient,
    mode: OutputMode,
) -> anyhow::Result<()> {
    match cmd {
        ChannelCmd::List { community, .. } => {
            let value = helpers::send(
                client,
                IpcRequest::Community(CommunityRequest::Channels(ChannelRequest::ChannelList(
                    channels::ChannelList {
                        community: community.clone(),
                    },
                ))),
            )
            .await?;
            if mode.is_structured() {
                return format::print_structured(&value, mode);
            }
            let rows = value.as_array().map_or_default(|arr| {
                arr.iter()
                    .map(|ch| {
                        vec![
                            ch.get("name")
                                .and_then(|v| v.as_str())
                                .unwrap_or("?")
                                .to_string(),
                            ch.get("kind")
                                .and_then(|v| v.as_str())
                                .unwrap_or("text")
                                .to_string(),
                            ch.get("topic")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                        ]
                    })
                    .collect::<Vec<_>>()
            });
            table::print_table(&["Name", "Kind", "Topic"], &rows, mode)
        }
        ChannelCmd::Create {
            community,
            name,
            kind,
            category,
            topic,
            slowmode,
        } => {
            let validated_name = helpers::validate_name(name, "Channel")?;
            let value = helpers::send(
                client,
                IpcRequest::Community(CommunityRequest::Channels(ChannelRequest::ChannelCreate(
                    channels::ChannelCreate {
                        community: community.clone(),
                        name: validated_name,
                        kind: kind.clone(),
                        category: category.clone(),
                        topic: topic.clone(),
                        slowmode_seconds: slowmode.unwrap_or(0),
                        parent_voice_channel: None,
                    },
                ))),
            )
            .await?;
            format::print_structured(&value, mode)
        }
        ChannelCmd::Delete { community, channel } => {
            let channel_id = channel.clone();
            let value = helpers::send(
                client,
                IpcRequest::Community(CommunityRequest::Channels(ChannelRequest::ChannelDelete(
                    channels::ChannelDelete {
                        community: community.clone(),
                        channel_id,
                    },
                ))),
            )
            .await?;
            format::print_structured(&value, mode)
        }
        ChannelCmd::Update {
            community,
            channel,
            name,
            topic,
            slowmode,
        } => {
            let channel_id = channel.clone();
            let validated_name = name
                .as_ref()
                .map(|n| helpers::validate_name(n, "Channel"))
                .transpose()?;
            let value = helpers::send(
                client,
                IpcRequest::Community(CommunityRequest::Channels(ChannelRequest::ChannelUpdate(
                    channels::ChannelUpdate {
                        community: community.clone(),
                        channel_id,
                        name: validated_name,
                        topic: topic.clone(),
                        slowmode_seconds: *slowmode,
                    },
                ))),
            )
            .await?;
            format::print_structured(&value, mode)
        }
        ChannelCmd::Send {
            community,
            channel,
            message,
            reply_to,
        } => {
            let value = helpers::send(
                client,
                IpcRequest::Community(CommunityRequest::Messages(
                    ChannelMessageRequest::ChannelSend(messages::ChannelSend {
                        community: community.clone(),
                        channel: channel.clone(),
                        body: message.clone(),
                        reply_to: reply_to.clone(),
                        draft: None,
                    }),
                )),
            )
            .await?;
            format::print_structured(&value, mode)
        }
        ChannelCmd::ForumPost {
            community,
            channel,
            title,
            message,
            tag,
        } => {
            let (anchor, channel_id) = resolve_channel(client, community, channel).await?;
            let value = helpers::send(
                client,
                IpcRequest::Community(CommunityRequest::Rich(RichRequest::CreateForumPost(
                    rich::CreateForumPost {
                        community: anchor,
                        channel_id,
                        title: title.clone(),
                        forum_tag: tag.clone(),
                        body: message.clone(),
                    },
                ))),
            )
            .await?;
            format::print_structured(&value, mode)
        }
        ChannelCmd::History {
            community,
            channel,
            limit,
            before,
            since,
        } => {
            let (anchor, channel_id) = resolve_channel(client, community, channel).await?;
            let value = helpers::send(
                client,
                IpcRequest::Community(CommunityRequest::Messages(
                    ChannelMessageRequest::ChannelMessages(messages::ChannelMessages {
                        channel: channel_id,
                        limit: u32::try_from(*limit).unwrap_or(u32::MAX),
                        before: before.clone(),
                    }),
                )),
            )
            .await?;
            let page = history_page::read::<ChannelMessageView>(value)?.since(*since);
            if mode.is_structured() {
                return format::print_structured(&page, mode);
            }
            let names = channel_message::member_names(client, &anchor).await?;
            channel_message::print_history(&page.messages, &names)?;
            match &page.older {
                Some(older) => format::print_text(&history_page::older_line(older)?),
                None => Ok(()),
            }
        }
        ChannelCmd::EditMessage {
            community,
            channel,
            msg_id,
            ..
        }
        | ChannelCmd::DeleteMessage {
            community,
            channel,
            msg_id,
        }
        | ChannelCmd::RemoveMessage {
            community,
            channel,
            msg_id,
            ..
        } => channel_message::dispatch_change(cmd, community, channel, msg_id, client, mode).await,
        ChannelCmd::Watch { community, channel } => {
            watch_channel(client, community, channel, mode).await
        }
        ChannelCmd::Pin {
            community,
            channel,
            msg_id,
        } => {
            let (community, channel_id) = resolve_channel(client, community, channel).await?;
            let message_id = msg_id.clone();
            let pin = PinRequest::MessagePin(pins::MessagePin {
                community,
                channel_id,
                message_id,
            });
            send_pin(client, pin, mode).await
        }
        ChannelCmd::Unpin {
            community,
            channel,
            msg_id,
        } => {
            let (community, channel_id) = resolve_channel(client, community, channel).await?;
            let message_id = msg_id.clone();
            let unpin = PinRequest::MessageUnpin(pins::MessageUnpin {
                community,
                channel_id,
                message_id,
            });
            send_pin(client, unpin, mode).await
        }
    }
}

async fn send_pin(
    client: &DaemonClient,
    request: PinRequest,
    mode: OutputMode,
) -> anyhow::Result<()> {
    let request = IpcRequest::Community(CommunityRequest::Pins(request));
    let value = helpers::send(client, request).await?;
    format::print_structured(&value, mode)
}

/// The anchor key of `community` and the id of its channel `channel`;
/// the user may have given either names or keys.
async fn resolve_channel(
    client: &DaemonClient,
    community: &str,
    channel: &str,
) -> anyhow::Result<(String, String)> {
    let target = channel_message::target(client, community, channel).await?;
    Ok((target.anchor, target.channel_id))
}

/// `channel watch`: stream one channel's messages until Ctrl-C.
async fn watch_channel(
    client: &DaemonClient,
    community: &str,
    channel: &str,
    mode: OutputMode,
) -> anyhow::Result<()> {
    use rekindle_types::subscription_events::{
        ChannelMessageEvent, EventCategory, SubscriptionEvent, SubscriptionFilter,
    };
    // Events name the community by anchor key and the channel by id.
    let (anchor, channel_id) = resolve_channel(client, community, channel).await?;
    let names = channel_message::member_names(client, &anchor).await?;
    let filter = SubscriptionFilter {
        categories: Some(vec![EventCategory::ChannelMessage]),
        community_scope: Some(anchor),
        call_scope: None,
    };
    let body = |text: &Option<String>| {
        text.as_deref().map_or_else(
            || "(encrypted — key not yet received)".to_owned(),
            rekindle_utils::text::sanitize_for_display,
        )
    };
    crate::watch::stream(client, vec![filter], mode, |event| match event {
        SubscriptionEvent::ChannelMessage(ChannelMessageEvent::New {
            channel,
            sender_pseudonym,
            timestamp,
            body: text,
            automod_blurred,
            ..
        }) if *channel == channel_id => Some(format!(
            "[{}] {}: {}",
            rekindle_client::fmt::format_time_short(*timestamp),
            rekindle_client::fmt::abbreviate_key(sender_pseudonym),
            if *automod_blurred {
                rekindle_client::fmt::AUTOMOD_BLURRED.to_owned()
            } else {
                body(text)
            }
        )),
        SubscriptionEvent::ChannelMessage(ChannelMessageEvent::Edited {
            channel,
            message_id,
            body: text,
            ..
        }) if *channel == channel_id => Some(format!(
            "(edited {}) {}",
            rekindle_client::fmt::abbreviate_key(message_id),
            body(text)
        )),
        SubscriptionEvent::ChannelMessage(ChannelMessageEvent::Deleted {
            channel,
            message_id,
            removed_by,
            ..
        }) if *channel == channel_id => {
            // Plan E3.3 E4 and M4: never "erased".
            let outcome = removed_by.as_ref().map_or(
                channel_message::MessageChangeOutcome::DeletedForMembers,
                |by| channel_message::MessageChangeOutcome::Removed { by: by.clone() },
            );
            Some(channel_message::outcome_line(message_id, &outcome, &names))
        }
        _ => None,
    })
    .await
}
