//! The `bootstrap` stream (plan E3.2 join step 5, D22; ADR 0011 "joining
//! works with nobody online"): our `MemberJoined` handed to the inviter
//! when no member answered at the join. The row of the stream of
//! `<community>` holds the inviter's member record and the op's hash (the
//! op itself is in our op store). Each attempt reads the inviter's
//! current route from its `M`/6 and makes the exchange
//! (`HostGovernance::bootstrap_exchange`). A peer's reply or delivered
//! community key confirms the membership and removes the row. A refusal
//! withdraws a pending join. Our leave or removal discards the row.

use std::sync::Arc;

use async_trait::async_trait;
use rekindle_outbox::{
    AttemptOutcome, Deadline, Entry, Outbox, OutboxDeps as _, OutboxError, OutboxRow, StateChange,
    StreamKind,
};
use rekindle_types::message::SendState;

use super::{storage, HostOutbox, OutboxSlot, StreamSender};
use crate::host::adapters::governance::HostGovernance;

/// The reason a row of a community we left settles with.
pub const LEFT: &str = "left";

/// The payload: `op hash (32) ‖ inviter member record`.
fn encode(hash: &[u8; 32], inviter_record: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(32 + inviter_record.len());
    out.extend_from_slice(hash);
    out.extend_from_slice(inviter_record.as_bytes());
    out
}

fn decode(payload: &[u8]) -> Option<([u8; 32], &str)> {
    let hash = payload.get(..32)?.try_into().ok()?;
    let record = std::str::from_utf8(payload.get(32..)?).ok()?;
    (!record.is_empty()).then_some((hash, record))
}

/// The inviter's route read for an attempt, when it may be called: none
/// read, or a blob the transport knows dead (plan RV1g B3: Veilid's
/// `RouteChange`, until a newer `M`/6, a probe's answer or the failure
/// cache's expiry), defers the row without a call.
fn callable(
    read: Option<Vec<u8>>,
    dead: impl FnOnce(&[u8]) -> bool,
) -> Result<Vec<u8>, AttemptOutcome> {
    match read {
        Some(route) if dead(&route) => Err(AttemptOutcome::Deferred),
        Some(route) => Ok(route),
        None => Err(AttemptOutcome::Deferred),
    }
}

/// Say an attempt that did not land (diag RC3, the AB1 `route_trace`
/// pattern): at info, so a real-app log shows the row draining; the
/// community id and the attempt number only, no name or content.
fn not_landed(community: &str, row: &OutboxRow, reason: &str) {
    tracing::info!(
        community,
        attempt = row.attempts.saturating_add(1),
        %reason,
        "bootstrap exchange attempt did not land; the row stays queued"
    );
}

struct BootstrapSender(HostGovernance);

#[async_trait]
impl StreamSender for BootstrapSender {
    async fn send(&self, row: &OutboxRow) -> AttemptOutcome {
        let Some(community) = row.stream.strip_prefix("bootstrap:") else {
            return AttemptOutcome::Wedged(format!("not a bootstrap stream: {}", row.stream));
        };
        let Some((hash, inviter_record)) = decode(&row.payload) else {
            return AttemptOutcome::Wedged("malformed bootstrap row".into());
        };
        let governance = &self.0;
        if !governance.holds_community(community) {
            // Our leave or removal discards the row; one reaching here met
            // a community we do not hold (finding JW2: attempted before the
            // unlock restored it), so it is said, not settled silently.
            tracing::warn!(
                community,
                "bootstrap row of a community we do not hold: settled left"
            );
            return AttemptOutcome::Superseded(LEFT.to_owned());
        }
        let Some(joined) = governance.held_joined(community, &hash).await else {
            return AttemptOutcome::Wedged("our MemberJoined is not held".into());
        };
        let read = governance.inviter_route(community, inviter_record).await;
        if governance.join_confirmed(community).await {
            return AttemptOutcome::Receipted;
        }
        let reason = if read.is_some() {
            "the inviter's route is known dead"
        } else {
            "the inviter's route was not read"
        };
        let route = match callable(read, |blob| governance.route_declared_dead(blob)) {
            Ok(route) => route,
            Err(outcome) => {
                not_landed(community, row, reason);
                return outcome;
            }
        };
        if !governance.holds_community(community) {
            return AttemptOutcome::Superseded(LEFT.to_owned());
        }
        use crate::host::adapters::governance::Exchange;
        match (governance)
            .bootstrap_exchange(community, &route, inviter_record, &joined)
            .await
        {
            Exchange::Merged => {
                tracing::info!(community, "bootstrap exchange answered: the join is known");
                AttemptOutcome::Receipted
            }
            Exchange::Refused(refused) => {
                governance
                    .withdraw_refused_join(community, &hash, &refused)
                    .await;
                AttemptOutcome::Superseded(refused.to_string())
            }
            Exchange::Unanswered(_) if governance.join_confirmed(community).await => {
                AttemptOutcome::Receipted
            }
            Exchange::Unanswered(reason) => {
                not_landed(community, row, &reason);
                AttemptOutcome::Deferred
            }
        }
    }
}

/// The unlocked identity's `bootstrap` streams.
pub struct Bootstraps(Arc<Outbox<HostOutbox>>);

impl Bootstraps {
    /// Commit the exchange of our `MemberJoined` (`hash`) of `community`
    /// with the inviter whose record is `inviter_record`, if catch-up has
    /// not already confirmed our membership.
    ///
    /// # Errors
    /// The storage failed, or the row is already queued.
    pub async fn queue(
        &self,
        community: &str,
        inviter_record: &str,
        hash: &[u8; 32],
    ) -> Result<(), OutboxError> {
        let row = self.0.new_row(Entry {
            kind: StreamKind::Bootstrap,
            scope: community.to_owned(),
            client_id: format!("bootstrap:{community}:{}", hex::encode(hash)),
            payload: encode(hash, inviter_record),
            deadline: Deadline::Horizon,
        });
        let deps = self.0.deps();
        let (db, owner) = deps.db()?;
        let community = community.to_owned();
        let stored = row.clone();
        let seq = db
            .call(move |conn| {
                use rekindle_db::repo::{communities::join, outbox};
                let tx = conn.transaction()?;
                if join::confirmed(&tx, &owner, &community)? {
                    return Ok(None);
                }
                let seq = outbox::append(
                    &tx,
                    &outbox::NewRow {
                        owner_key: &owner,
                        stream: &stored.stream,
                        client_id: &stored.client_id,
                        kind: stored.kind.as_str(),
                        payload: &stored.payload,
                        next_at: stored.next_at,
                        deadline: stored.deadline,
                        depends_on: None,
                    },
                    None,
                )?;
                tx.commit()?;
                Ok(Some(seq))
            })
            .await
            .map_err(|error| storage(&error))?;
        if let Some(stream_seq) = seq {
            deps.publish(StateChange {
                stream: row.stream,
                stream_seq,
                client_id: row.client_id,
                kind: row.kind,
                state: SendState::Queued,
                wedge_reason: None,
                retry: None,
            });
            self.0.wake();
        }
        Ok(())
    }
}

impl OutboxSlot {
    /// The running outbox's `bootstrap` streams.
    pub(crate) fn bootstraps(&self) -> Option<Bootstraps> {
        self.current.read().clone().map(Bootstraps)
    }

    /// Hand the community streams (`mek_transfer`, `bootstrap`) to their
    /// senders once the unlock restored every community and its stored keys
    /// (unlock step 3e'''). Both read the community from that cache: one
    /// attempted while it is still empty finds no community and would
    /// settle as left or departed, so the exchange the last lock left
    /// unanswered was dropped for good (finding JW2). Until then their rows
    /// defer (`Senders::send` with no sender, kept with their backoff).
    /// Each held community's `bootstrap` row is then made due at once: the
    /// unlock re-drives the exchange rather than waiting out its backoff.
    pub(crate) async fn hand_over_communities(&self, governance: HostGovernance) {
        let communities = governance.held_communities();
        self.install_mek_transfer_sender(governance.clone());
        (self.senders).install(StreamKind::Bootstrap, Arc::new(BootstrapSender(governance)));
        let Some(outbox) = self.current.read().clone() else {
            return;
        };
        for community in communities {
            if let Err(error) = outbox
                .bring_forward(StreamKind::Bootstrap, &community)
                .await
            {
                tracing::warn!(%error, "bootstrap exchange not brought forward at unlock");
            }
        }
    }
}

#[cfg(test)]
mod tests;
