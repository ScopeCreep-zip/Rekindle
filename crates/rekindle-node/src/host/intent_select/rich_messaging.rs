//! The selection of a reaction, thread or poll write (plan E3.1 E3): the
//! channel it is in — a thread's parent channel — and the members it
//! reaches.

use rekindle_idempotency::intent_gate::Selection;
use rekindle_ipc::protocol::Refusal;
use rekindle_ipc::protocol::{community::rich, RichRequest};
use rekindle_types::intent::{IntentKind, Reversibility, Subject};

use super::community::{channel_name, community, members};
use crate::daemon::dispatch::DaemonContext;
use crate::host::adapters::channel::HostChannel;

/// Fill `s` for a reaction, thread or poll write.
///
/// # Errors
/// The community is not joined, or the thread is not in its governance.
pub(super) fn selection(
    ctx: &DaemonContext,
    request: &RichRequest,
    s: &mut Selection,
) -> Result<(), Refusal> {
    let (target, channel) = match request {
        RichRequest::ReactionAdd(rich::ReactionAdd {
            community,
            channel_id,
            ..
        })
        | RichRequest::ReactionRemove(rich::ReactionRemove {
            community,
            channel_id,
            ..
        })
        | RichRequest::ThreadCreate(rich::ThreadCreate {
            community,
            channel_id,
            ..
        })
        | RichRequest::CreateForumPost(rich::CreateForumPost {
            community,
            channel_id,
            ..
        })
        | RichRequest::PollCreate(rich::PollCreate {
            community,
            channel_id,
            ..
        })
        | RichRequest::PollVote(rich::PollVote {
            community,
            channel_id,
            ..
        })
        | RichRequest::PollClose(rich::PollClose {
            community,
            channel_id,
            ..
        }) => (community.clone(), channel_id.clone()),
        RichRequest::ThreadArchive(rich::ThreadArchive {
            community: c,
            thread_id,
        })
        | RichRequest::ThreadUnarchive(rich::ThreadUnarchive {
            community: c,
            thread_id,
        })
        | RichRequest::ThreadSend(rich::ThreadSend {
            community: c,
            thread_id,
            ..
        }) => {
            let (id, _) = community(ctx, c)?;
            let parent = HostChannel::new(ctx)
                .thread_parent(&id, thread_id)
                .map_err(|_| Refusal::new(404, "thread not found"))?;
            (c.clone(), parent)
        }
        other => {
            return Err(Refusal::new(
                500,
                format!("{} is not a reaction, thread or poll write", other.name()),
            ));
        }
    };
    let (id, community_name) = community(ctx, &target)?;
    s.subject = Subject::Channel {
        name: channel_name(ctx, &id, &channel),
        community_name,
        id: channel,
    };
    s.notifies = members(ctx, &id);
    match request {
        RichRequest::ReactionAdd(_) => {
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::RemoveReaction);
        }
        RichRequest::ReactionRemove(_) => {
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::AddReaction);
        }
        RichRequest::ThreadArchive(_) => {
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::UnarchiveThread);
        }
        _ => {}
    }
    Ok(())
}
