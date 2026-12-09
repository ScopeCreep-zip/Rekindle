//! Backend-originated intents (ADR 0019): a review the Host raises itself,
//! with no window asking, held in the intent gate and announced as
//! `IntentPending` to every frontend, and handed in the held set
//! (`SubscriptionEvent::HeldReviews`) to every window that subscribes
//! while it is held. The friend adapter's session-reset,
//! re-initiation and identity-rotation holds and the community
//! `ReEnrolDevice` review (plan E3.2 S7d-keys.10) share it.

use std::sync::Arc;
use std::time::Duration;

use rekindle_idempotency::intent_gate::INTENT_TTL_MS;
use rekindle_ipc::protocol::{CommunityRequest, IpcRequest, IpcResponse, LifecycleRequest};
use rekindle_types::intent::{Classified, HeldReview, IntentId, IntentKind, IntentReview};
use rekindle_types::subscription_events::SubscriptionEvent;

use crate::daemon::dispatch::DaemonContext;
use crate::host::gate::IntentOwner;

/// Why a backend hold was not raised.
#[derive(Debug)]
pub(crate) enum HoldRefused {
    /// No identity is unlocked.
    Locked,
    /// The review could not be built (its selection's answer).
    Select(String),
    /// The gate refused it (full, or the hold failed).
    Gate(String),
}

/// How the backend review changed the held set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HoldOutcome {
    Created,
    Unchanged,
    Replaced,
}

/// Hold `action` (with `cancel`, run on Cancel) under `kind` and announce
/// it. An unchanged selection for the same action keeps its hold. A changed
/// selection replaces the older hold without running its cancel, provided
/// the new hold fits (plan audit D-4).
///
/// # Errors
/// [`HoldRefused`].
pub(crate) async fn raise(
    ctx: &DaemonContext,
    action: IpcRequest,
    cancel: Option<IpcRequest>,
    kind: IntentKind,
    same: fn(&IpcRequest, &IpcRequest) -> bool,
) -> Result<HoldOutcome, HoldRefused> {
    let owner = IntentOwner::buddy(ctx.require_owner().map_err(|_| HoldRefused::Locked)?, false);
    let selection = crate::host::intent_select::select(ctx, &action, kind)
        .await
        .map_err(|e| HoldRefused::Select(format!("{e:?}")))?;
    // Keep concurrent raises' events in the same order as their gate changes.
    let mut publication = ctx.backend_hold_publication.lock();
    if ctx.require_owner().map_err(|_| HoldRefused::Locked)? != owner.identity {
        return Err(HoldRefused::Locked);
    }
    let Some((review, replaced)) = ctx
        .intents
        .hold_backend(owner, selection, action, cancel, same, ctx.clock.now_ms())
        .map_err(|e| HoldRefused::Gate(e.to_string()))?
    else {
        return Ok(HoldOutcome::Unchanged);
    };
    if replaced {
        publish_held(ctx, &mut publication, super::held_reviews_of(ctx));
    }
    publish_pending(ctx, &mut publication, review);
    Ok(if replaced {
        HoldOutcome::Replaced
    } else {
        HoldOutcome::Created
    })
}

/// External links enter with no originating webview. Only the invite
/// requests accepted by the shell's link parser can be held here.
pub(super) async fn deep_link(ctx: &DaemonContext, request: IpcRequest) -> Result<(), IpcResponse> {
    if !matches!(
        request,
        IpcRequest::Community(CommunityRequest::Lifecycle(
            LifecycleRequest::CommunityJoin { .. }
        )) | IpcRequest::FriendAddFromInvite { .. }
            | IpcRequest::FriendAddFromCode { .. }
    ) {
        return Err(IpcResponse::error(400, "not an invite link"));
    }
    crate::validation::validate_request(&request)?;
    let identity = ctx.require_owner()?;
    let Some(Classified::Intent(kind)) = rekindle_types::intent::kind_of(request.name()) else {
        return Err(IpcResponse::error(400, "unclassified invite link"));
    };
    let selection = super::intent_select::select(ctx, &request, kind).await?;
    let mut publication = ctx.backend_hold_publication.lock();
    if ctx.require_owner()? != identity {
        return Err(IpcResponse::error(409, "the identity changed"));
    }
    let owner = IntentOwner::buddy(identity, true);
    let now = ctx.clock.now_ms();
    if ctx
        .intents
        .held_reviews(&owner, now)
        .iter()
        .any(|(_, review)| {
            ctx.intents
                .held_action(review.intent_id, &owner)
                .is_some_and(|held| same_link(&held, &request))
        })
    {
        return Ok(());
    }
    let review = ctx
        .intents
        .hold(owner, selection, request, None, INTENT_TTL_MS, now)
        .map_err(|e| super::gate::gate_error(&e))?;
    publish_pending(ctx, &mut publication, review);
    Ok(())
}

fn same_link(a: &IpcRequest, b: &IpcRequest) -> bool {
    match (a, b) {
        (
            IpcRequest::FriendAddFromCode {
                code: a,
                message: am,
            },
            IpcRequest::FriendAddFromCode {
                code: b,
                message: bm,
            },
        ) => a == b && am == bm,
        (
            IpcRequest::FriendAddFromInvite { invite: a },
            IpcRequest::FriendAddFromInvite { invite: b },
        )
        | (
            IpcRequest::Community(CommunityRequest::Lifecycle(LifecycleRequest::CommunityJoin {
                invite: a,
            })),
            IpcRequest::Community(CommunityRequest::Lifecycle(LifecycleRequest::CommunityJoin {
                invite: b,
            })),
        ) => a == b,
        _ => false,
    }
}

fn publish_pending(ctx: &DaemonContext, next_expiry: &mut Option<u64>, review: IntentReview) {
    let at = review.expires_at_ms;
    *next_expiry = Some(next_expiry.map_or(at, |next| next.min(at)));
    let hold_id = Some(review.intent_id);
    ctx.publish_event(SubscriptionEvent::IntentPending { review, hold_id });
    ctx.backend_hold_changed.notify_one();
}

fn publish_held(ctx: &DaemonContext, next_expiry: &mut Option<u64>, held: Vec<HeldReview>) {
    *next_expiry = held.iter().map(|entry| entry.review.expires_at_ms).min();
    ctx.publish_event(SubscriptionEvent::HeldReviews(held));
}

/// Publish a change after an answer, including a refreshed review whose
/// commit id changed while its publication id stayed the same.
pub(super) fn answered(ctx: &DaemonContext, intent_id: IntentId) {
    let mut publication = ctx.backend_hold_publication.lock();
    let held = super::held_reviews_of(ctx);
    if held.iter().all(|entry| entry.review.intent_id != intent_id) {
        publish_held(ctx, &mut publication, held);
        ctx.backend_hold_changed.notify_one();
    }
}

/// Withdraw backend reviews whose action was answered through another path.
pub(crate) fn withdraw(ctx: &DaemonContext, matches: impl Fn(&IpcRequest) -> bool) {
    let mut publication = ctx.backend_hold_publication.lock();
    let Ok(identity) = ctx.require_owner() else {
        return;
    };
    let before = super::held_reviews_of(ctx);
    ctx.intents.retain_held(|owner, action| {
        owner.conn.is_some() || owner.identity != identity || !matches(action)
    });
    let after = super::held_reviews_of(ctx);
    if before != after {
        publish_held(ctx, &mut publication, after);
        ctx.backend_hold_changed.notify_one();
    }
}

/// Wake for the next held review's expiry even when nobody tries to answer it.
pub(super) fn watch_expiry(ctx: &DaemonContext, scope: &Arc<rekindle_lifecycle::SessionScope>) {
    let Some(ctx) = ctx.this.upgrade() else {
        return;
    };
    scope.spawn_with_token_or_drop("backend review expiry", move |stop| async move {
        loop {
            let next = {
                let mut publication = ctx.backend_hold_publication.lock();
                if publication.is_some_and(|at| at <= ctx.clock.now_ms()) {
                    publish_held(&ctx, &mut publication, super::held_reviews_of(&ctx));
                }
                *publication
            };
            let expiry = async {
                match next {
                    Some(at) => {
                        tokio::time::sleep(Duration::from_millis(
                            at.saturating_sub(ctx.clock.now_ms()),
                        ))
                        .await;
                    }
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                () = stop.cancelled() => return,
                () = ctx.backend_hold_changed.notified() => {}
                () = expiry => {}
            }
        }
    });
}

#[cfg(test)]
#[path = "backend_hold_tests.rs"]
mod tests;
