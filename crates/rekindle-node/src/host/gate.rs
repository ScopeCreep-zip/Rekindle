//! The one intent gate (plan D3.3, U1.5; ADR 0019; r9 §7.6), in
//! `HostApi::call`: after clearance and `validate_request`, before dispatch.
//!
//! A request the command table does not know is refused (fail closed); a
//! read or plumbing request dispatches; an intent is selected
//! (`intent_select`) and handed to the gate, which runs a Routine one at
//! once (answered with its reversibility) and holds any other, answered
//! with `IntentRequired(IntentReview)`. `IntentCommit` recomputes the
//! selection from the held request and runs it once on the proof its class
//! demands; a passphrase is checked off the executor before the gate's
//! lock, against the same attempt limiter the unlock counts on. A commit
//! of a review held on a peer's verified key changing is the user's
//! acknowledgement of the change ([`Acknowledged`], plan E2.3).

use rekindle_idempotency::intent_gate::{
    Committed, Gate, GateError, GateOwner, IntentGate, Selection, BACKEND_HOLD_TTL_MS,
};
use rekindle_ipc::message::SecurityLevel;
use rekindle_ipc::protocol::{
    identity, IdentityRequest, IpcRequest, IpcResponse, NodeRequest, Refusal,
};
use rekindle_types::intent::{
    effective_class, kind_of, Classified, Escalation, Fact, IntentId, IntentKind, IntentOutcome,
    IntentProof, ProofRequired, Reversibility,
};
use rekindle_types::subscription_events::SubscriptionEvent;

use crate::daemon::dispatch::DaemonContext;
use rekindle_ipc::{Caller, ConnId};

/// Who asked for an action, or answers a review.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Requester {
    /// The Host itself.
    Host,
    /// A client the unlocked identity trusts as its person's.
    Person,
    /// An automation, by its key.
    Agent([u8; 32]),
    /// A client nothing is known of: before an unlock, or not registered.
    Unknown,
}

impl Requester {
    fn of(caller: &Caller) -> Self {
        match (caller.clearance, caller.static_key) {
            (SecurityLevel::Agent, Some(key)) => Self::Agent(key),
            (SecurityLevel::Open, _) | (SecurityLevel::Agent, None) => Self::Unknown,
            (SecurityLevel::Authenticated | SecurityLevel::Internal | SecurityLevel::Admin, _) => {
                Self::Person
            }
        }
    }
}

/// Who holds an action: the connection that selected it (`None` for one
/// the backend began, and for one an automation asked for, which its person
/// answers from any client of theirs), the identity it is for, and who
/// asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntentOwner {
    pub conn: Option<ConnId>,
    pub identity: String,
    pub asker: Requester,
}

impl IntentOwner {
    /// The Host, for what it holds itself and for what is held for the
    /// person of `identity`.
    pub(crate) fn host(identity: String) -> Self {
        Self {
            conn: None,
            identity,
            asker: Requester::Host,
        }
    }
}

impl GateOwner for IntentOwner {
    type Identity = String;

    fn identity(&self) -> &String {
        &self.identity
    }

    /// The connection that selected it; for one held for the person, any
    /// client of theirs (first commit wins). An automation is told the id
    /// of the review it waits for, so knowing one is no right to answer it,
    /// on that connection or on another.
    fn may_act_for(&self, held: &Self) -> bool {
        match held.conn {
            Some(conn) => self.conn == Some(conn),
            None => {
                matches!(self.asker, Requester::Host | Requester::Person)
                    && self.identity == held.identity
            }
        }
    }
}

/// The host's gate over IPC requests.
pub type HostGate = IntentGate<IpcRequest, IntentOwner, IpcResponse>;

/// What committing a held action acknowledged, for its dispatch (plan
/// E2.3). Signal holds a send to a contact whose verified safety number
/// changed until the user confirms it, and the confirmation is the
/// acknowledgement: here the action's own write clears the change
/// (`signal_identities::acknowledging`), so the action and the
/// acknowledgement commit together; `verified` stays cleared until the
/// user marks the new key verified.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Acknowledged {
    /// The review was held on `VerifiedKeyChanged` for the peer the
    /// request names.
    pub key_change: bool,
}

impl Acknowledged {
    /// Nothing: a request that ran without a review, or whose review held
    /// no acknowledgeable fact.
    pub const NOTHING: Self = Self { key_change: false };

    /// What a commit of a review with `escalations` acknowledges.
    #[must_use]
    pub fn of(escalations: &[Escalation]) -> Self {
        Self {
            key_change: escalations
                .iter()
                .any(|e| matches!(e, Escalation::VerifiedKeyChanged { .. })),
        }
    }
}

/// Validate, refuse a bus client what would end the app's own process, gate,
/// dispatch.
pub(crate) async fn run(ctx: &DaemonContext, request: IpcRequest, caller: &Caller) -> IpcResponse {
    if let Err(rejection) = crate::validation::validate_request(&request) {
        return rejection.into();
    }
    if let Some(refused) = crate::daemon::dispatch::shell::refusal(ctx, &request, caller) {
        return refused.into();
    }
    match request {
        IpcRequest::IntentCommit { .. } | IpcRequest::IntentCancel { .. }
            if caller.clearance == SecurityLevel::Agent =>
        {
            IpcResponse::error(
                403,
                "only the person can answer a review, on a client of theirs",
            )
        }
        IpcRequest::IntentCommit { intent_id, proof } => {
            commit(ctx, caller, intent_id, proof).await
        }
        IpcRequest::Undo { id } => {
            let caller_owner = provisional_owner(ctx, caller);
            match ctx.undo.take(id, &caller_owner, ctx.clock.now_ms()) {
                // The inverse is a request of its own: selected, classified
                // and run (or held) as if the user had sent it.
                Some(inverse) => Box::pin(begin(ctx, caller, inverse)).await,
                None => IpcResponse::error(404, "nothing to undo: the offer expired or was used"),
            }
        }
        IpcRequest::IntentCancel { intent_id } => cancel(ctx, caller, intent_id).await,
        other => begin(ctx, caller, other).await,
    }
}

async fn cancel(ctx: &DaemonContext, caller: &Caller, intent_id: IntentId) -> IpcResponse {
    let owner = provisional_owner(ctx, caller);
    let held = ctx.intents.held_for(intent_id, &owner);
    let on_cancel = match ctx.intents.cancel(intent_id, &owner) {
        Ok(on_cancel) => on_cancel,
        Err(e) => return gate_error(&e),
    };
    if let Some((held_for, hold_id)) = held {
        settled(ctx, &held_for, hold_id, IntentOutcome::Declined);
    }
    // A backend hold's Cancel is the user's answer (a session reset
    // declined, plan E2.1): it runs, unreviewed, since the click is the
    // user's act.
    if let Some(on_cancel) = on_cancel {
        let answered = ctx
            .dispatch_in_lane(on_cancel, caller, Acknowledged::NOTHING)
            .await;
        if let IpcResponse::Error { message, .. } = &answered {
            tracing::warn!(error = %message, "a held action's cancel answer failed");
        }
    }
    IpcResponse::ok(&serde_json::json!({ "cancelled": intent_id }))
}

/// Tell that the review held as `hold_id` was answered: the person's other
/// clients still show it, and an automation may wait for it. One that a
/// connection holds was only ever shown there, so nothing is told of it.
fn settled(ctx: &DaemonContext, held_for: &IntentOwner, hold_id: IntentId, outcome: IntentOutcome) {
    if held_for.conn.is_none() {
        // After the event that said it is held (`backend_hold`).
        let _publication = ctx.backend_hold_publication.lock();
        ctx.publish_event(SubscriptionEvent::IntentSettled { hold_id, outcome });
    }
}

async fn begin(ctx: &DaemonContext, caller: &Caller, request: IpcRequest) -> IpcResponse {
    let kind = match kind_of(request.name()) {
        Some(Classified::NotAnIntent) => {
            return ctx
                .dispatch_in_lane(request, caller, Acknowledged::NOTHING)
                .await;
        }
        Some(Classified::Intent(kind)) => kind,
        // `cargo xtask check-intent-table` keeps every request in the
        // table; a name it does not know is refused, not run.
        None => {
            return IpcResponse::error(
                400,
                format!("{} is not in the command table", request.name()),
            );
        }
    };
    let owner = owner_of(ctx, caller, &request);
    let selection = match select_for(ctx, &request, kind, owner.asker).await {
        Ok(selection) => selection,
        Err(refused) => return refused.into(),
    };
    let reversibility = selection.reversibility;
    let inverse = super::intent_select::inverse(ctx, &request, reversibility);
    match gated(ctx, owner.clone(), selection, request) {
        // An action that ran at once was never reviewed, so it
        // acknowledges nothing (a `VerifiedKeyChanged` would have held it).
        Ok(Gate::Run(request)) => {
            let response = ctx
                .dispatch_in_lane(request, caller, Acknowledged::NOTHING)
                .await;
            ran(ctx, response, reversibility, owner, inverse)
        }
        Ok(Gate::Review(review)) => IpcResponse::IntentRequired(review),
        Err(e) => gate_error(&e),
    }
}

/// The selection of `request` as `asker`'s: an automation's says which one
/// asked, since who reviews it did not.
async fn select_for(
    ctx: &DaemonContext,
    request: &IpcRequest,
    kind: IntentKind,
    asker: Requester,
) -> Result<Selection, Refusal> {
    let mut selection = super::intent_select::select(ctx, request, kind).await?;
    if let Requester::Agent(key) = asker {
        let registry = ctx.registry.read().await;
        let Some(name) = registry.lookup_name(&key) else {
            return Err(Refusal::new(403, "this automation was revoked"));
        };
        selection.facts.push(Fact::AskedByAgent {
            name: name.to_owned(),
        });
    }
    Ok(selection)
}

/// Run `request` now or hold it. What an automation asked for is held for
/// its person and told to their clients, as the Host's own reviews are.
fn gated(
    ctx: &DaemonContext,
    owner: IntentOwner,
    selection: Selection,
    request: IpcRequest,
) -> Result<Gate<IpcRequest>, GateError> {
    let now_ms = ctx.clock.now_ms();
    if !matches!(owner.asker, Requester::Agent(_)) {
        return ctx.intents.begin(owner, selection, request, now_ms);
    }
    // The events keep the order of the gate's changes (`backend_hold`).
    let _publication = ctx.backend_hold_publication.lock();
    let gated = ctx
        .intents
        .begin_for(owner, selection, request, BACKEND_HOLD_TTL_MS, now_ms)?;
    if let Gate::Review(review) = &gated {
        ctx.publish_event(SubscriptionEvent::IntentPending {
            review: review.clone(),
            hold_id: Some(review.intent_id),
        });
    }
    Ok(gated)
}

/// Drop what the revoked automation `key` waits for, and tell the person's
/// clients that it is gone.
pub(crate) fn clear_agent(ctx: &DaemonContext, key: [u8; 32]) {
    let _publication = ctx.backend_hold_publication.lock();
    ctx.intents
        .clear_matching(|owner| owner.asker == Requester::Agent(key));
    ctx.publish_event(SubscriptionEvent::HeldReviews(super::held_reviews_of(ctx)));
}

async fn commit(
    ctx: &DaemonContext,
    caller: &Caller,
    intent_id: IntentId,
    proof: IntentProof,
) -> IpcResponse {
    let provisional = provisional_owner(ctx, caller);
    let Some(held) = ctx.intents.held_action(intent_id, &provisional) else {
        // A repeated commit: the first run consumed the held action.
        return match ctx.intents.ran(intent_id, &provisional).await {
            Some(response) => response,
            None => gate_error(&GateError::UnknownIntent),
        };
    };
    let Some(Classified::Intent(kind)) = kind_of(held.name()) else {
        return gate_error(&GateError::UnknownIntent);
    };
    let Some((held_for, hold_id)) = ctx.intents.held_for(intent_id, &provisional) else {
        return gate_error(&GateError::UnknownIntent);
    };
    let fresh = match select_for(ctx, &held, kind, held_for.asker).await {
        Ok(selection) => selection,
        Err(refused) => return refused.into(),
    };
    let owner = owner_of(ctx, caller, &held);
    let now_ms = ctx.clock.now_ms();
    // Argon2id runs here, off the executor and outside the gate's lock;
    // the gate then counts a failure on the shared limiter.
    let needs_passphrase =
        effective_class(kind, &fresh.escalations).proof() == ProofRequired::Passphrase;
    // The duress check runs before the lockout test (plan E7.1).
    let passphrase_ok = match (&proof, needs_passphrase) {
        (IntentProof::Passphrase(passphrase), true) => {
            match passphrase_opens(ctx, &held, &owner.identity, passphrase).await {
                Proof::Duress => {
                    return crate::daemon::dispatch::quick_wipe_on_duress(ctx)
                        .await
                        .into();
                }
                Proof::Opens => ctx.identity_attempts.check(&owner.identity, now_ms).is_ok(),
                Proof::Wrong => false,
            }
        }
        _ => false,
    };
    let reversibility = fresh.reversibility;
    let inverse = super::intent_select::inverse(ctx, &held, reversibility);
    let undo_owner = owner.clone();
    // The commit runs only on the fresh selection matching the review the
    // user answered, so what it acknowledges is what they saw.
    let acknowledged = Acknowledged::of(&fresh.escalations);
    let outcome = ctx
        .intents
        .commit_and_run(
            intent_id,
            &owner,
            &proof,
            fresh,
            move |_| passphrase_ok,
            now_ms,
            |request| async move {
                // The result cache wraps this run in its own future, which
                // holds it more than once: the dispatch is boxed off it
                // (clippy large_futures).
                let response = Box::pin(ctx.dispatch_in_lane(request, caller, acknowledged)).await;
                let outcome = match &response {
                    IpcResponse::Ok { .. } => IntentOutcome::Done,
                    IpcResponse::IntentRequired(_) | IpcResponse::Error { .. } => {
                        IntentOutcome::Failed
                    }
                };
                settled(ctx, &held_for, hold_id, outcome);
                ran(ctx, response, reversibility, undo_owner, inverse)
            },
        )
        .await;
    match outcome {
        Ok(Committed::Ran(response)) => response,
        Ok(Committed::Review(review)) => IpcResponse::IntentRequired(review),
        Err(e) => gate_error(&e),
    }
}

/// The identity an action is for: the one it names, else the unlocked one
/// (none while locked).
fn identity_of(ctx: &DaemonContext, request: &IpcRequest) -> String {
    match request {
        IpcRequest::Identity(
            IdentityRequest::Unlock(identity::Unlock { identity, .. })
            | IdentityRequest::Delete(identity::Delete { identity }),
        ) => identity.clone(),
        _ => ctx.require_owner().unwrap_or_default(),
    }
}

fn owner_of(ctx: &DaemonContext, caller: &Caller, request: &IpcRequest) -> IntentOwner {
    let asker = Requester::of(caller);
    IntentOwner {
        // No connection of an automation's holds what its person answers.
        conn: (!matches!(asker, Requester::Agent(_))).then_some(caller.conn),
        identity: identity_of(ctx, request),
        asker,
    }
}

/// The caller before the held request is known: its connection decides
/// (`may_act_for`), the identity is the unlocked one.
fn provisional_owner(ctx: &DaemonContext, caller: &Caller) -> IntentOwner {
    IntentOwner {
        conn: Some(caller.conn),
        identity: ctx.require_owner().unwrap_or_default(),
        asker: Requester::of(caller),
    }
}

/// What a Protected proof's passphrase is.
enum Proof {
    Opens,
    Wrong,
    /// The armed duress passphrase of a candidate vault (plan E7.1).
    Duress,
}

/// Whether `passphrase` opens the vault the action is for: the identity it
/// names or the unlocked one; for a wipe while locked, any identity on the
/// root (every identity it deletes is protected by its own passphrase).
/// Every candidate is checked, so a duress match is never skipped.
async fn passphrase_opens(
    ctx: &DaemonContext,
    request: &IpcRequest,
    identity: &str,
    passphrase: &str,
) -> Proof {
    let root = ctx.root.clone();
    let candidates: Vec<String> =
        if identity.is_empty() && matches!(request, IpcRequest::Node(NodeRequest::Wipe(_))) {
            match super::identity::list(&root) {
                Ok(entries) => entries.into_iter().map(|e| e.public_key).collect(),
                Err(e) => {
                    tracing::warn!(error = %e, "identity registry unreadable for a wipe proof");
                    return Proof::Wrong;
                }
            }
        } else {
            vec![identity.to_string()]
        };
    let passphrase = zeroize::Zeroizing::new(passphrase.to_string());
    let checked = rekindle_lifecycle::run_blocking(move || {
        let mut proof = Proof::Wrong;
        for candidate in &candidates {
            match super::identity::passphrase_matches(&root, candidate, &passphrase) {
                Err(super::identity::IdentityError::Duress) => return Proof::Duress,
                Ok(true) => proof = Proof::Opens,
                Ok(false) | Err(_) => {}
            }
        }
        proof
    })
    .await;
    checked.unwrap_or(Proof::Wrong)
}

/// An action that ran: answered with its reversibility and, when it is
/// undoable and its inverse was computed, the undo offer for it.
fn ran(
    ctx: &DaemonContext,
    response: IpcResponse,
    reversibility: Reversibility,
    owner: IntentOwner,
    inverse: Option<IpcRequest>,
) -> IpcResponse {
    match response {
        IpcResponse::Ok { data, .. } => {
            let undo = inverse
                .filter(|_| reversibility == Reversibility::Undoable)
                .and_then(|inverse| {
                    let Some(Classified::Intent(kind)) = kind_of(inverse.name()) else {
                        return None;
                    };
                    Some(
                        ctx.undo
                            .offer(owner, inverse, kind, ctx.clock.now_ms(), ctx.rng.as_ref()),
                    )
                });
            IpcResponse::Ok {
                data,
                reversibility: Some(reversibility),
                undo,
            }
        }
        other => other,
    }
}

fn gate_error(e: &GateError) -> IpcResponse {
    let code = match e {
        GateError::UnknownIntent => 404,
        // 401, never 403 (IJ3): the proof did not authenticate the commit,
        // and only this answer keeps a review open for another proof. An
        // action's own refusal (403, a join not admitted) ends the review
        // with its reason.
        GateError::WrongProof => 401,
        GateError::Locked { .. } | GateError::TooManyPending => 429,
    };
    IpcResponse::error(code, e.to_string())
}

/// Drop every action held and every undo offered for connection `conn`
/// (it closed).
pub(crate) fn clear_connection(ctx: &DaemonContext, conn: u64) {
    let closed = |owner: &IntentOwner| owner.conn == Some(ConnId::Bus(conn));
    ctx.intents.clear_matching(closed);
    ctx.undo.clear_matching(closed);
}

#[cfg(test)]
#[path = "gate_tests.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "agent_review_tests.rs"]
mod agent_review_tests;

#[cfg(test)]
#[path = "community_join_tests.rs"]
mod community_join_tests;
