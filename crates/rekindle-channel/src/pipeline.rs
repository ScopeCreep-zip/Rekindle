//! Our channel posts (plan E3.3): written, forwarded, or a thread reply shown
//! in its channel too. Each is prepared, then committed with the message it
//! shows here ([`ChannelMessagingDeps::commit_posts`]), then announced to our
//! own frontends; the stream's sender seals it and appends it to our member
//! record's channel outbox (`M`/4, [`crate::outbox_send::drain_posts`]), and the
//! outbox moves its state. Nothing is stored for a post that is refused, so its
//! text is still the user's to send.

use rekindle_types::draft::SentDraft;
use rekindle_types::epoch::StreamPlace;
use rekindle_types::hybrid_time::HybridTime;
use rekindle_types::message::{ChannelPost, PostEntry, SendState};
use rekindle_types::own_post::{OwnPost, ShownPost};
use rekindle_types::permissions::{BYPASS_SLOWMODE, SEND_MESSAGES};
use rekindle_types::thread::ThreadReplyRef;

use crate::awaiting_key::{must_wait, release_if_keyed, KEY_WAIT_MS};
use crate::deps::{ChannelMessagingDeps, SentChannelMessageEcho};
use crate::error::ChannelError;
use crate::send::slowmode_check;

/// Architecture §28.7 — slowmode gate that combines the pure
/// `slowmode_check` decision with the `BYPASS_SLOWMODE` permission
/// shortcut. Adapter supplies the channel snapshot + permission bits.
pub fn enforce_slowmode_with_bypass<D: ChannelMessagingDeps>(
    deps: &D,
    community_id: &str,
    channel_id: &str,
    now_ms: i64,
) -> Result<(), ChannelError> {
    let Some(channel) = deps.channel_info(community_id, channel_id) else {
        return Ok(());
    };
    let Some(seconds) = channel.slowmode_seconds.filter(|&s| s > 0) else {
        return Ok(());
    };
    let perms = deps.compute_my_permissions(community_id);
    if perms & BYPASS_SLOWMODE == BYPASS_SLOWMODE {
        return Ok(());
    }
    let last_send = u64::try_from(channel.last_send_at_ms.unwrap_or(0)).unwrap_or(0);
    let now = u64::try_from(now_ms).unwrap_or(0);
    slowmode_check(Some(seconds), last_send, now).map_err(|e| match e {
        ChannelError::SlowmodeActive { wait_ms } => {
            let remaining_secs = wait_ms.div_ceil(1000);
            ChannelError::Adapter(format!(
                "slowmode active — wait {remaining_secs}s before sending again"
            ))
        }
        other => other,
    })
}

pub(crate) fn random_message_id(prefix: &str) -> String {
    format!(
        "{prefix}{}",
        hex::encode(rekindle_utils::random::id_bytes_16())
    )
}

/// A post that is queued.
#[derive(Debug, Clone)]
pub struct ChannelSendResult {
    pub state: SendState,
    pub message_id: String,
    pub timestamp_ms: u64,
}

/// Whether we may post in `channel_id` at `now_ms`: refused in a forum
/// channel, without `SEND_MESSAGES`, or under slowmode (with the
/// `BYPASS_SLOWMODE` shortcut).
///
/// # Errors
/// The channel is unknown, or a rule above refuses the post.
pub(crate) fn check_may_post<D: ChannelMessagingDeps>(
    deps: &D,
    community_id: &str,
    channel_id: &str,
    now_ms: i64,
) -> Result<(), ChannelError> {
    let info = deps
        .channel_info(community_id, channel_id)
        .ok_or_else(|| ChannelError::ChannelNotFound(channel_id.into()))?;
    if info.is_forum {
        return Err(ChannelError::Adapter(
            "forum channels accept posts only through thread creation".into(),
        ));
    }
    deps.require_channel_permission(community_id, Some(channel_id), SEND_MESSAGES)?;
    enforce_slowmode_with_bypass(deps, community_id, channel_id, now_ms)
}

/// Send `body` to `channel_id`, a reply to the message `reply_to` when given,
/// typed as `draft` when given.
///
/// # Errors
/// It is refused ([`check_may_post`]), we hold no pseudonym, or the commit
/// failed; nothing is sent.
pub async fn send_channel_message<D: ChannelMessagingDeps>(
    deps: &D,
    community_id: &str,
    channel_id: &str,
    body: &str,
    reply_to: Option<String>,
    draft: Option<SentDraft>,
) -> Result<ChannelSendResult, ChannelError> {
    let shown = ShownPost {
        body: body.to_string(),
        reply_to,
        ..ShownPost::default()
    };
    let post = prepare_post(deps, community_id, channel_id, shown, PostEntry::Message).await?;
    commit_post(deps, post, draft).await
}

/// Our thread reply `reply`, to be shown in the thread's `channel_id` too.
///
/// # Errors
/// As [`send_channel_message`].
pub(crate) async fn prepare_broadcast<D: ChannelMessagingDeps>(
    deps: &D,
    community_id: &str,
    channel_id: &str,
    body: &str,
    reply: ThreadReplyRef,
) -> Result<OwnPost, ChannelError> {
    let shown = ShownPost {
        body: body.to_string(),
        broadcast_of: Some(reply.clone()),
        ..ShownPost::default()
    };
    prepare_post(
        deps,
        community_id,
        channel_id,
        shown,
        PostEntry::Broadcast { reply },
    )
    .await
}

/// Check and stamp a post that shows `shown`. With no key for the channel yet,
/// or an earlier post still waiting for it, the post waits for the key, for at
/// most [`KEY_WAIT_MS`]; it is never refused for that (plan E3.2 S7l, F9-1).
async fn prepare_post<D: ChannelMessagingDeps>(
    deps: &D,
    community_id: &str,
    channel_id: &str,
    shown: ShownPost,
    entry: PostEntry,
) -> Result<OwnPost, ChannelError> {
    let time: HybridTime = deps.stamp(community_id);
    check_may_post(deps, community_id, channel_id, time.wall_ms_i64())?;
    let sender = deps
        .my_pseudonym_hex(community_id)
        .or_else(|| deps.owner_key())
        .ok_or_else(|| ChannelError::PseudonymKeyMissing(community_id.into()))?;
    let waits = must_wait(deps, community_id, channel_id).await?;
    Ok(OwnPost {
        post: ChannelPost {
            governance_cut: Vec::new(),
            community: community_id.to_string(),
            channel: channel_id.to_string(),
            message: random_message_id("msg_"),
            time,
            entry,
        },
        shown: Some(ShownPost { sender, ..shown }),
        waits_until: waits.then(|| time.wall_ms_i64().saturating_add(KEY_WAIT_MS)),
    })
}

async fn commit_post<D: ChannelMessagingDeps>(
    deps: &D,
    post: OwnPost,
    draft: Option<SentDraft>,
) -> Result<ChannelSendResult, ChannelError> {
    let places = deps.commit_posts(vec![post.clone()], draft).await?;
    let place = (places.first().copied())
        .ok_or_else(|| ChannelError::Adapter("a stored post has no place".into()))?;
    Ok(announce_post(deps, post, place).await)
}

/// Show `own`, committed at `stream_place`, to our own frontends. It is sent
/// whatever happens here, so nothing here is an error.
pub(crate) async fn announce_post<D: ChannelMessagingDeps>(
    deps: &D,
    own: OwnPost,
    stream_place: StreamPlace,
) -> ChannelSendResult {
    let state = own.state();
    let OwnPost { post, shown, .. } = own;
    let shown = shown.unwrap_or_default();
    deps.emit_chat_event_local(&SentChannelMessageEcho {
        community_id: post.community.clone(),
        message_id: post.message.clone(),
        sender_pseudonym: shown.sender,
        time: post.time,
        stream_place,
        body: shown.body,
        channel_id: post.channel.clone(),
        reply_to: shown.reply_to,
        broadcast_of: shown.broadcast_of,
        forwarded_from_author: shown.forwarded_from,
    });
    if state == SendState::AwaitingKey {
        // After the echo: a frontend has no row to mark before it.
        deps.emit_send_state(&post.community, &post.channel, &post.message, state);
        if let Err(error) = release_if_keyed(deps, &post.community, &post.channel).await {
            tracing::warn!(%error, "a queued post waits for its channel's next key");
        }
    }
    ChannelSendResult {
        state,
        message_id: post.message,
        timestamp_ms: post.time.wall_ms,
    }
}

/// Source/destination identifiers for a channel forward.
///
/// Borrows every id (`&'a str`) because the orchestrator already holds
/// these as owned strings; forwarding only reads them for cache lookup
/// and the destination write, so no clones are needed.
pub struct ForwardChannelMessageParams<'a> {
    pub source_community: &'a str,
    pub source_channel: &'a str,
    pub source_message: &'a str,
    pub dest_community: &'a str,
    pub dest_channel: &'a str,
}

/// Forward a cached source message into a destination channel, the source's
/// body sealed when the stream drains it. Cross-community-safe because
/// pseudonyms aren't linkable across community-scoped derivations
/// (architecture §6.5).
///
/// # Errors
/// As [`send_channel_message`], or we do not hold the source.
pub async fn forward_channel_message<D: ChannelMessagingDeps>(
    deps: &D,
    params: ForwardChannelMessageParams<'_>,
) -> Result<ChannelSendResult, ChannelError> {
    let source = deps
        .find_channel_message_by_id(params.source_channel, params.source_message)
        .await
        .ok_or_else(|| ChannelError::Adapter("source message not in local cache".into()))?;
    let shown = ShownPost {
        body: source.body,
        forwarded_from: Some(source.sender_key.clone()),
        ..ShownPost::default()
    };
    let entry = PostEntry::Forward {
        original_channel: params.source_channel.to_string(),
        original_message: params.source_message.to_string(),
        original_author: source.sender_key,
    };
    let post = prepare_post(
        deps,
        params.dest_community,
        params.dest_channel,
        shown,
        entry,
    )
    .await?;
    commit_post(deps, post, None).await
}
