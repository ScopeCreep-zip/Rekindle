//! A community's channel and category administration (plan E3.1 E1).

use rekindle_governance::overwrite::OverwriteTarget;
use rekindle_ipc::protocol::{community::channels, ChannelRequest};

use super::{channel, community, hex16, name, slowmode, text, Checked, MAX_TOPIC_LEN};

/// Most channels or categories one reorder names.
const MAX_ORDERED: usize = 1024;
/// Most tags a forum channel carries.
const MAX_FORUM_TAGS: usize = 32;

fn ordered(ids: &[String], check: impl Fn(&str) -> Checked) -> Checked {
    if ids.len() > MAX_ORDERED {
        return Err(rekindle_ipc::protocol::Refusal::new(
            400,
            format!("at most {MAX_ORDERED} ids may be ordered"),
        ));
    }
    ids.iter().try_for_each(|id| check(id))
}

/// An overwrite targets a role by its 32 lowercase hex or a member by its
/// 64: the one canonical key the governance merge stores and every
/// permission reader looks up (`OverwriteTarget`). Anything else would be
/// stored under a key no reader finds, so it is refused here.
fn target(target_type: &str, target_id: &str) -> Checked {
    OverwriteTarget::parse(target_type, target_id)
        .map(drop)
        .ok_or_else(|| {
            rekindle_ipc::protocol::Refusal::new(
                400,
                "an overwrite targets a role (32 lowercase hex) or a member (64 lowercase hex)",
            )
        })
}

/// Channel and category administration: names, ids, tags and targets.
pub(super) fn check(request: &ChannelRequest) -> Checked {
    match request {
        ChannelRequest::ChannelRename(channels::ChannelRename {
            community: c,
            channel_id,
            name: n,
        }) => {
            community(c)?;
            channel(channel_id)?;
            name(n, "channel")
        }
        ChannelRequest::ChannelMove(channels::ChannelMove {
            community: c,
            channel_id,
            category,
        }) => {
            community(c)?;
            channel(channel_id)?;
            category
                .as_deref()
                .map_or(Ok(()), |id| hex16(id, "category"))
        }
        ChannelRequest::ChannelReorder(channels::ChannelReorder {
            community: c,
            channel_ids,
        }) => {
            community(c)?;
            ordered(channel_ids, channel)
        }
        ChannelRequest::ChannelSetSlowmode(channels::ChannelSetSlowmode {
            community: c,
            channel_id,
            seconds,
        }) => {
            community(c)?;
            channel(channel_id)?;
            slowmode(*seconds)
        }
        ChannelRequest::ChannelSetTopic(channels::ChannelSetTopic {
            community: c,
            channel_id,
            topic,
        }) => {
            community(c)?;
            channel(channel_id)?;
            text(topic, MAX_TOPIC_LEN, "topic")
        }
        ChannelRequest::ChannelSetForumTags(channels::ChannelSetForumTags {
            community: c,
            channel_id,
            forum_tags,
        }) => {
            community(c)?;
            channel(channel_id)?;
            if forum_tags.len() > MAX_FORUM_TAGS {
                return Err(rekindle_ipc::protocol::Refusal::new(
                    400,
                    format!("a forum carries at most {MAX_FORUM_TAGS} tags"),
                ));
            }
            forum_tags.iter().try_for_each(|tag| name(tag, "forum tag"))
        }
        ChannelRequest::ChannelOverwriteSet(channels::ChannelOverwriteSet {
            community: c,
            channel_id,
            target_type,
            target_id,
            allow: _,
            deny: _,
        })
        | ChannelRequest::ChannelOverwriteDelete(channels::ChannelOverwriteDelete {
            community: c,
            channel_id,
            target_type,
            target_id,
        }) => {
            community(c)?;
            channel(channel_id)?;
            target(target_type, target_id)
        }
        ChannelRequest::CategoryCreate(channels::CategoryCreate {
            community: c,
            name: n,
        }) => {
            community(c)?;
            name(n, "category")
        }
        ChannelRequest::CategoryDelete(channels::CategoryDelete {
            community: c,
            category_id,
        }) => {
            community(c)?;
            hex16(category_id, "category")
        }
        ChannelRequest::CategoryRename(channels::CategoryRename {
            community: c,
            category_id,
            name: n,
        }) => {
            community(c)?;
            hex16(category_id, "category")?;
            name(n, "category")
        }
        ChannelRequest::CategoryReorder(channels::CategoryReorder {
            community: c,
            category_ids,
        }) => {
            community(c)?;
            ordered(category_ids, |id| hex16(id, "category"))
        }
        other => unreachable!("{} is not a channel request", other.name()),
    }
}
