//! The selection of a channel and category request (plans D3.3, E3.1).

use rekindle_ipc::protocol::community::channels;

use super::{
    channel_delete_escalations, channel_name, community, members, ChannelRequest, DaemonContext,
    IntentKind, Refusal, Reversibility, Selection, Subject,
};

/// `selection` for the channel and category requests.
pub(super) async fn selection(
    ctx: &DaemonContext,
    request: &ChannelRequest,
    s: &mut Selection,
) -> Result<(), Refusal> {
    match request {
        ChannelRequest::ChannelCreate(channels::ChannelCreate {
            community: target,
            name,
            ..
        }) => {
            let (id, community_name) = community(ctx, target)?;
            s.subject = Subject::Channel {
                community_name,
                id: String::new(),
                name: name.clone(),
            };
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::DeleteChannel);
            s.notifies = members(ctx, &id);
        }
        ChannelRequest::ChannelDelete(channels::ChannelDelete {
            community: target,
            channel_id: channel,
        })
        | ChannelRequest::ChannelUpdate(channels::ChannelUpdate {
            community: target,
            channel_id: channel,
            ..
        })
        | ChannelRequest::ChannelRename(channels::ChannelRename {
            community: target,
            channel_id: channel,
            ..
        })
        | ChannelRequest::ChannelMove(channels::ChannelMove {
            community: target,
            channel_id: channel,
            ..
        })
        | ChannelRequest::ChannelSetTopic(channels::ChannelSetTopic {
            community: target,
            channel_id: channel,
            ..
        })
        | ChannelRequest::ChannelSetSlowmode(channels::ChannelSetSlowmode {
            community: target,
            channel_id: channel,
            ..
        })
        | ChannelRequest::ChannelSetForumTags(channels::ChannelSetForumTags {
            community: target,
            channel_id: channel,
            ..
        })
        | ChannelRequest::ChannelOverwriteSet(channels::ChannelOverwriteSet {
            community: target,
            channel_id: channel,
            ..
        })
        | ChannelRequest::ChannelOverwriteDelete(channels::ChannelOverwriteDelete {
            community: target,
            channel_id: channel,
            ..
        }) => {
            let (id, community_name) = community(ctx, target)?;
            s.subject = Subject::Channel {
                name: channel_name(ctx, &id, channel),
                community_name,
                id: channel.clone(),
            };
            s.notifies = members(ctx, &id);
            if matches!(request, ChannelRequest::ChannelUpdate(_)) {
                s.reversibility = Reversibility::Undoable;
            }

            if matches!(request, ChannelRequest::ChannelDelete(_)) {
                s.escalations = channel_delete_escalations(ctx, &id, channel).await?;
            }
        }
        ChannelRequest::ChannelReorder(channels::ChannelReorder {
            community: target, ..
        })
        | ChannelRequest::CategoryCreate(channels::CategoryCreate {
            community: target, ..
        })
        | ChannelRequest::CategoryDelete(channels::CategoryDelete {
            community: target, ..
        })
        | ChannelRequest::CategoryRename(channels::CategoryRename {
            community: target, ..
        })
        | ChannelRequest::CategoryReorder(channels::CategoryReorder {
            community: target, ..
        }) => {
            let (id, name) = community(ctx, target)?;
            if matches!(request, ChannelRequest::CategoryCreate(_)) {
                s.reversibility = Reversibility::ReversibleByInverse(IntentKind::DeleteCategory);
            }
            s.notifies = members(ctx, &id);
            s.subject = Subject::Community { id, name };
        }
        ChannelRequest::ChannelList(_) => {}
    }
    Ok(())
}
