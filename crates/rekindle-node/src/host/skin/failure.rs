//! `SkinApplyFailed` (plan SK2-T1): a window could not apply a skin (an
//! image that did not decode, a stylesheet that did not load) and kept
//! the skin it shows. The window only reports; the Host decides (lead
//! decisions 51, 52): it logs the failure, tells that window and Settings
//! (`SystemEvent::SkinApplyFailed`, with its words for the failure, which
//! it also answers the reporting window with), and ends a trial of that skin at
//! once, so a library skin that does not render is not left on screen
//! for the rest of "Keep this skin?".
//!
//! The first report of a (skin, cause) logs at WARN, ends any trial and
//! tells Settings. Every distinct reporting window gets its own event
//! with the same trial outcome. Later reports log at DEBUG. Applying the
//! skin afresh ([`ToldFailures::applying`]) or locking the identity clears
//! the record. A window too small for a skin gets its own layout notice
//! without ending a trial or telling Settings.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use rekindle_ipc::protocol::{IpcRequest, IpcResponse};
use rekindle_types::dto::skin_library::SkinApplyFailure;
use rekindle_types::subscription_events::{SubscriptionEvent, SystemEvent};

use super::trial;
use crate::daemon::dispatch::DaemonContext;

/// The windows already told for each (skin, cause) and its trial outcome.
#[derive(Default)]
pub(crate) struct ToldFailures {
    told: parking_lot::Mutex<HashMap<(String, SkinApplyFailure), ToldFailure>>,
}

struct ToldFailure {
    windows: HashSet<String>,
    reverted: bool,
}

impl ToldFailures {
    /// Record a new reporting window, taking any trial with the first report.
    fn record(
        &self,
        window: &str,
        skin: &str,
        cause: &SkinApplyFailure,
        take_trial: impl FnOnce() -> bool,
    ) -> Option<(bool, bool)> {
        match self.told.lock().entry((skin.to_owned(), cause.clone())) {
            Entry::Vacant(entry) => {
                let reverted = take_trial();
                entry.insert(ToldFailure {
                    windows: HashSet::from([window.to_owned()]),
                    reverted,
                });
                Some((true, reverted))
            }
            Entry::Occupied(mut entry) => {
                let told = entry.get_mut();
                told.windows
                    .insert(window.to_owned())
                    .then_some((false, told.reverted))
            }
        }
    }

    /// The windows apply `skin` afresh (a choice, a trial, a revert, a
    /// re-apply): its failures are new again.
    pub(crate) fn applying(&self, skin: &str) {
        self.told.lock().retain(|(told, _), _| told != skin);
    }

    /// The identity locks: nothing it was told is held.
    pub(crate) fn clear(&self) {
        self.told.lock().clear();
    }
}

/// The router's arm for `SkinApplyFailed`. Answered before unlock too
/// (the login window's device skin); a trial needs an unlocked identity.
pub(crate) async fn report(ctx: &DaemonContext, request: IpcRequest) -> IpcResponse {
    let IpcRequest::SkinApplyFailed {
        window,
        skin,
        cause,
    } = request
    else {
        unreachable!("{} is not SkinApplyFailed", request.name());
    };
    let skin = match skin {
        Some(skin) => skin,
        None if matches!(cause, SkinApplyFailure::LoadTimeout { .. }) => {
            match super::serve::resolved(ctx).await {
                Ok(skin) => skin,
                Err(response) => return response,
            }
        }
        None => return IpcResponse::error(400, "skin failure has no skin id"),
    };
    // Every reporting window shows the Host's words for its failure.
    let notice = cause.notice();
    if matches!(cause, SkinApplyFailure::WindowTooSmall { .. }) {
        ctx.publish_event(SubscriptionEvent::System(SystemEvent::SkinApplyFailed {
            window,
            skin,
            cause,
            notice: notice.clone(),
            reverted: false,
            notify_settings: false,
        }));
        return IpcResponse::ok(&notice);
    }
    let recorded = ctx.skin.failures.record(&window, &skin, &cause, || {
        ctx.require_owner()
            .is_ok_and(|owner| trial::take_failed(ctx, &owner, &skin))
    });
    if !matches!(recorded, Some((true, _))) {
        tracing::debug!(%window, %skin, ?cause, "another report of a skin apply failure");
    }
    let Some((first, reverted)) = recorded else {
        return IpcResponse::ok(&notice);
    };
    if first {
        tracing::warn!(%window, %skin, ?cause, "a window could not apply a skin");
        if reverted {
            trial::revert_announced(ctx).await;
        }
    }
    ctx.publish_event(SubscriptionEvent::System(SystemEvent::SkinApplyFailed {
        window,
        skin,
        cause,
        notice: notice.clone(),
        reverted,
        notify_settings: first,
    }));
    IpcResponse::ok(&notice)
}
