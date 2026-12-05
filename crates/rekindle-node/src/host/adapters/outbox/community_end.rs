//! Outbox work settled in the transaction that ends our membership.

use rekindle_db::repo::{messages, outbox as repo};
use rekindle_db::rusqlite::{self, Transaction};
use rekindle_outbox::StreamKind;
use rekindle_types::message::SendState;

use super::OutboxSlot;
use crate::host::adapters::governance::HostGovernance;

pub(crate) const MEMBERSHIP_ENDED: &str = "Membership ended.";

/// Cancel the community's work, including old join-inbox rows whose
/// stream is scoped to the inbox record. A held departure keeps its
/// signed governance chain until it can publish MemberLeft.
pub(crate) fn cancel_community_work(
    tx: &Transaction<'_>,
    owner: &str,
    community: &str,
    keep_governance_chain: bool,
    reason: &str,
) -> rusqlite::Result<Vec<repo::Row>> {
    let mut rows = Vec::new();
    for (kind, suffix) in [
        (StreamKind::Bootstrap, ""),
        (StreamKind::GovernanceOp, ""),
        (StreamKind::ChannelPost, ":"),
        (StreamKind::MekTransfer, ":"),
        (StreamKind::MediaKey, "/"),
    ] {
        if kind == StreamKind::GovernanceOp && keep_governance_chain {
            continue;
        }
        let prefix = kind.stream(&format!("{community}{suffix}"));
        rows.extend(
            repo::prefix_rows(tx, owner, &prefix)?
                .into_iter()
                .filter(|row| !suffix.is_empty() || row.stream == prefix),
        );
    }
    rows.extend(
        repo::prefix_rows(tx, owner, super::join_inbox::STREAM_PREFIX)?
            .into_iter()
            .filter(|row| super::join_inbox::belongs_to(&row.payload, community)),
    );
    for row in &rows {
        repo::settle_in(tx, owner, &row.client_id, SendState::Failed)?;
        if row.kind == StreamKind::ChannelPost.as_str() {
            messages::channel::fail_own_post(tx, owner, &row.client_id, reason)?;
        }
    }
    Ok(rows)
}

impl HostGovernance {
    /// Release cancelled signing reservations and publish failed post echoes
    /// after the membership transaction commits.
    pub(crate) fn finish_cancelled_work(
        &self,
        community: &str,
        rows: Vec<repo::Row>,
        reason: &str,
    ) {
        let ctx = self.context();
        let barrier = ctx.communities.unlock_barriers().of(community);
        for row in &rows {
            if row.kind == StreamKind::GovernanceOp.as_str() {
                barrier.settled(&row.client_id);
            }
        }
        ctx.outbox.echo_cancelled_posts(rows, reason);
    }
}

impl OutboxSlot {
    fn echo_cancelled_posts(&self, rows: Vec<repo::Row>, reason: &str) {
        if let Some(outbox) = self.current.read().as_ref() {
            let rows: Vec<_> = rows
                .into_iter()
                .filter(|row| row.kind == StreamKind::ChannelPost.as_str())
                .filter_map(|row| {
                    super::row_of(row)
                        .inspect_err(|error| tracing::warn!(%error, "cancelled post not echoed"))
                        .ok()
                })
                .collect();
            outbox.echo_failed(&rows, reason);
        }
    }
}
