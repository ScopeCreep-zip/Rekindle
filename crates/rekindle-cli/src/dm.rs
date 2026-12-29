//! DM commands: send, inbox, watch, history, read marks, and the
//! outbox's retry and discard of a failed send.

use rekindle_ipc::protocol::{dm, outbox, IpcRequest, ReadingRequest};
use rekindle_types::read_position::Seen;
use rekindle_types::subscription_events::ConversationRef;

use crate::cli::DmCmd;
use crate::friend_ref;
use crate::helpers;
use crate::history_page;
use crate::output::format;
use crate::output::OutputMode;
use rekindle_client::DaemonClient;

pub async fn dispatch(cmd: &DmCmd, client: &DaemonClient, mode: OutputMode) -> anyhow::Result<()> {
    match cmd {
        DmCmd::Send {
            friend, message, ..
        } => {
            let send = dm::Send {
                peer_key: friend_ref::resolve(client, friend).await?,
                body: message.clone(),
                reply_to: None,
                draft: None,
            };
            format::print_structured(&helpers::ask(client, send).await?, mode)
        }
        DmCmd::Inbox {
            friend,
            limit,
            since,
        } => {
            let request = dm::Inbox {
                peer_key: friend_ref::resolve_opt(client, friend.as_deref()).await?,
                limit: *limit,
            };
            let mut inbox = helpers::ask(client, request).await?;
            if let Some(since) = since {
                // Newest first, so nothing after the limit would be left in.
                inbox.retain(|entry| entry.timestamp.cast_unsigned() >= *since);
            }
            format::print_structured(&inbox, mode)
        }
        DmCmd::Watch { friend } => {
            let friend = friend_ref::resolve_opt(client, friend.as_deref()).await?;
            watch_dms(client, friend.as_deref(), mode).await
        }
        DmCmd::History {
            friend,
            limit,
            before,
        } => {
            let history = dm::History {
                peer_key: friend_ref::resolve(client, friend).await?,
                limit: *limit,
                before: before.clone(),
            };
            let page = helpers::ask(client, history).await?;
            format::print_structured(&history_page::shown(page)?, mode)
        }
        DmCmd::Read { friend } => {
            let value = helpers::send(
                client,
                IpcRequest::Reading(ReadingRequest::MarkRead {
                    conversation: ConversationRef::dm(&friend_ref::resolve(client, friend).await?),
                    seen: Seen::Everything,
                }),
            )
            .await?;
            format::print_structured(&value, mode)
        }
        DmCmd::Retry { client_id } => {
            let request = outbox::Retry {
                client_id: client_id.clone(),
            };
            format::print_structured(&helpers::ask(client, request).await?, mode)
        }
        DmCmd::Discard { client_id } => {
            let request = outbox::Discard {
                client_id: client_id.clone(),
            };
            format::print_structured(&helpers::ask(client, request).await?, mode)
        }
    }
}

/// `dm watch`: stream incoming DMs until Ctrl-C, optionally from one
/// friend, by the key [`friend_ref::resolve`] gave.
async fn watch_dms(
    client: &DaemonClient,
    friend: Option<&str>,
    mode: OutputMode,
) -> anyhow::Result<()> {
    use rekindle_types::subscription_events::{
        ChannelMessageEvent, EventCategory, FriendEvent, SubscriptionEvent, SubscriptionFilter,
    };
    // Friend events too: a pin mismatch (plan E2.4, B3) refuses every DM.
    let filter =
        SubscriptionFilter::categories(vec![EventCategory::ChannelMessage, EventCategory::Friend]);
    crate::watch::stream(client, vec![filter], mode, |event| match event {
        SubscriptionEvent::ChannelMessage(ChannelMessageEvent::DirectMessageReceived {
            peer_key,
            sender_name,
            timestamp,
            body,
            decryption_failed,
            is_own,
            ..
        }) if friend.is_none_or(|f| f == peer_key) => {
            let who = if *is_own {
                "you".to_owned()
            } else {
                sender_name.as_deref().map_or_else(
                    || rekindle_client::fmt::abbreviate_key(peer_key),
                    rekindle_utils::text::sanitize_for_display,
                )
            };
            let text = if *decryption_failed {
                "(could not decrypt)".to_owned()
            } else {
                body.as_deref()
                    .map_or_else(String::new, rekindle_utils::text::sanitize_for_display)
            };
            Some(format!(
                "[{}] {who}: {text}",
                rekindle_client::fmt::format_time_short(*timestamp)
            ))
        }
        SubscriptionEvent::ChannelMessage(ChannelMessageEvent::DmSendStatus {
            conversation_id,
            client_id,
            state,
            ..
        }) if friend.is_none_or(|f| f == conversation_id) => Some(format!(
            "message {} to {}: {}",
            rekindle_client::fmt::abbreviate_key(client_id),
            rekindle_client::fmt::abbreviate_key(conversation_id),
            format!("{state:?}").to_lowercase()
        )),
        // The peer's chain retired entries we never fetched (plan E2.5).
        SubscriptionEvent::ChannelMessage(ChannelMessageEvent::DmHistoryGap {
            peer_key,
            through_seq,
            ..
        }) if friend.is_none_or(|f| f == peer_key) => Some(format!(
            "! some earlier messages from {} could not be delivered (through #{through_seq})",
            rekindle_client::fmt::abbreviate_key(peer_key)
        )),
        // A disappearing-message timer change (plan E7.1).
        SubscriptionEvent::ChannelMessage(ChannelMessageEvent::DisappearingTimerChanged {
            context,
            seconds,
            set_by,
            ..
        }) if friend.is_none_or(|f| f == context.id()) => Some(format!(
            "* {} set disappearing messages to {}",
            rekindle_client::fmt::abbreviate_key(set_by),
            if *seconds == 0 {
                "off".to_owned()
            } else {
                format!("{seconds} s")
            }
        )),
        SubscriptionEvent::ChannelMessage(ChannelMessageEvent::MessagesExpired {
            context,
            client_ids,
        }) if friend.is_none_or(|f| f == context.id()) => Some(format!(
            "* {} message(s) with {} disappeared",
            client_ids.len(),
            rekindle_client::fmt::abbreviate_key(context.id())
        )),
        SubscriptionEvent::Friend(FriendEvent::IdentityPinMismatch {
            peer_key,
            display_name,
        }) if friend.is_none_or(|f| f == peer_key) => Some(format!(
            "! {}'s keys are not signed by the identity you know. Nothing was sent; verify \
             their safety number.",
            rekindle_utils::text::sanitize_for_display(display_name)
        )),
        // Their identity rotated (plan audit R-5): name the new key, which
        // is the one to watch from now on.
        SubscriptionEvent::Friend(FriendEvent::KeyChanged { peer_key, new_key })
            if friend.is_none_or(|f| f == peer_key) =>
        {
            Some(format!(
                "! {} moved to a new identity key {}; verify their safety number. Watch the new \
                 key to follow them.",
                rekindle_client::fmt::abbreviate_key(peer_key),
                rekindle_client::fmt::abbreviate_key(new_key)
            ))
        }
        _ => None,
    })
    .await
}
