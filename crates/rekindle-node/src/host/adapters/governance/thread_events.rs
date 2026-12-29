//! Thread archive verdicts from the merged governance (plan E7.13 walk
//! 18 (a)), on both modes. An archive or a reopening is a governance entry
//! (`ThreadArchived` / `ThreadUnarchived`, `rekindle-channel`
//! `threads/lifecycle.rs`), so, like membership (`member_events.rs`), it is
//! read as the difference between the state last projected and the state
//! just merged, and published once as `ThreadArchiveChanged`. That covers
//! our own archive (the local merge of our own entry: the mesh never
//! echoes a frame to its sender) and every other member's (the merge of
//! the op they fetched), as Discord shows an archive to the archiver and
//! every member at once.
//!
//! A thread new to the merged state is published once as `ThreadCreated`
//! the same way (plan E3.2 S8-E): the signed `ThreadCreated` entry is the
//! only source, never an unsigned gossip frame. It is read from the state
//! as projected, so a thread held from a timed-out creator
//! (`hold_timed_out_threads`) is never announced.

use rekindle_governance::state::{GovernanceState, ThreadState};
use rekindle_governance_runtime::deps::GovernanceRuntimeDeps as _;
use rekindle_types::id::ThreadId;
use rekindle_types::subscription_events::{SocialEvent, SubscriptionEvent};

use super::HostGovernance;
use crate::host::adapters::channel::HostChannel;

/// Each thread whose manual archive state differs between `prev` and
/// `next`, as `(thread id hex, archived)`, in thread id order. A thread in
/// only one of the two (created, or held back) is no change of archive.
pub(super) fn thread_archive_transitions(
    prev: &GovernanceState,
    next: &GovernanceState,
) -> Vec<(String, bool)> {
    let mut changes: Vec<(String, bool)> = next
        .threads
        .iter()
        .filter_map(|(id, thread)| {
            let before = prev.threads.get(id)?.archived.is_some();
            let now = thread.archived.is_some();
            (before != now).then(|| (hex::encode(id.0), now))
        })
        .collect();
    changes.sort();
    changes
}

/// Each thread in `next` and not in `prev`, in thread id order.
pub(super) fn new_threads(
    prev: &GovernanceState,
    next: &GovernanceState,
) -> Vec<(ThreadId, ThreadState)> {
    let mut created: Vec<_> = next
        .threads
        .iter()
        .filter(|(id, _)| !prev.threads.contains_key(*id))
        .map(|(id, thread)| (*id, thread.clone()))
        .collect();
    created.sort_by_key(|(id, _)| id.0);
    created
}

impl HostGovernance {
    /// Publish each thread `projected` holds and `prev` did not (from
    /// [`new_threads`]), as the thread list gives it. Nothing on the first
    /// merge of a session: that is a load, which the thread list reads itself.
    pub(super) fn publish_thread_creations(
        &self,
        community_id: &str,
        prev: Option<&GovernanceState>,
    ) {
        let Some(prev) = prev else { return };
        let Some(projected) = self.ctx.communities.governance_state(community_id) else {
            return;
        };
        let created = new_threads(prev, &projected);
        if created.is_empty() {
            return;
        }
        let host = HostChannel::of_governance(self);
        let ctx = self.ctx.clone();
        let community = community_id.to_owned();
        self.scope().spawn_or_drop("thread creations", async move {
            for (id, thread) in created {
                match rekindle_channel::thread_info(&host, &community, id, &thread).await {
                    Ok(info) => {
                        ctx.publish_event(SubscriptionEvent::Social(SocialEvent::ThreadCreated {
                            community: community.clone(),
                            thread: Box::new(info),
                        }));
                    }
                    Err(error) => tracing::warn!(%error, "a merged thread was not announced"),
                }
            }
        });
    }

    /// Publish `changes` (from [`thread_archive_transitions`]) of
    /// `community_id`.
    pub(super) fn publish_thread_archive_changes(
        &self,
        community_id: &str,
        changes: Vec<(String, bool)>,
    ) {
        for (thread_id, archived) in changes {
            self.ctx.publish_event(SubscriptionEvent::Social(
                SocialEvent::ThreadArchiveChanged {
                    community: community_id.to_string(),
                    thread_id,
                    archived,
                },
            ));
        }
    }
}

#[cfg(test)]
#[path = "thread_events_tests.rs"]
mod tests;
