//! A window's skin apply state machine (plan SK4, ADR 0024): the pending
//! apply native delivered or a document claimed, its watchdog, the attempt
//! the document started, and the reveal gate it commits to.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use rekindle_types::dto::skin_library::SkinApplyFailure;
use tauri::ipc::Channel;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use super::super::skin_reveal::{SkinRevealGate, LOAD_LIMIT};

#[derive(Clone, Copy)]
pub(super) enum Opening {
    Waiting,
    Skinned,
    Failed,
}

// A document restart resets its local serial. Native attempt IDs are
// independent of a document and survive window label reuse.
static NEXT_APPLY_ID: AtomicU64 = AtomicU64::new(1);

pub(super) struct Apply {
    pub(super) skin: String,
    pub(super) href: String,
    pub(super) end: Instant,
    pub(super) started: Option<(String, Channel<&'static str>)>,
    pub(super) stop: CancellationToken,
}

impl Drop for Apply {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

pub(super) struct State {
    pub(super) gate: SkinRevealGate,
    pub(super) guarded_raise: Option<super::GuardedRaise>,
    pub(super) apply: Option<Apply>,
    pub(super) timed_out: Option<String>,
    pub(super) serial: u32,
    pub(super) staged: bool,
    pub(super) opening: watch::Sender<Opening>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            gate: SkinRevealGate::default(),
            guarded_raise: None,
            apply: None,
            timed_out: None,
            serial: 0,
            staged: false,
            opening: watch::channel(Opening::Waiting).0,
        }
    }
}

impl State {
    pub(super) fn new_document(&mut self) {
        self.apply = None;
        self.timed_out = None;
        self.serial = 0;
        self.gate.new_document();
        self.opening = watch::channel(Opening::Waiting).0;
    }

    pub(super) fn expects_delivery(&self, skin: &str, href: &str) -> bool {
        !self.gate.failed()
            && self.apply.as_ref().map_or_else(
                || !self.gate.committed_to(href),
                |apply| apply.skin != skin || apply.href != href,
            )
    }

    pub(super) fn deliver(
        &mut self,
        skin: String,
        href: String,
        now: Instant,
    ) -> (Instant, CancellationToken) {
        let stop = CancellationToken::new();
        let end = now + LOAD_LIMIT;
        self.timed_out = None;
        self.apply = Some(Apply {
            skin,
            href,
            end,
            started: None,
            stop: stop.clone(),
        });
        (end, stop)
    }

    /// Whether a webview's start of `serial` for (`skin`, `href`) needs a
    /// delivery (and watchdog) of its own first: a document's initial
    /// snapshot, when nothing is pending; and in an unframed window, which
    /// native delivers nothing to (Settings, the profile), a newer start
    /// for another sheet than the one pending replaces it. Native's own
    /// delivery is the newest skin in a framed window, so there a start for
    /// another sheet is a stale one and is left to `begin_apply` to refuse.
    /// Without the replacement a rapid switch lost its newest step: the
    /// document aborted A and started B before A's finish arrived, B was
    /// refused against A's pending record, and the window kept A's sheet
    /// (Linux skc: Settings and the profile one skin behind).
    pub(super) fn claim(
        &mut self,
        serial: u32,
        skin: &str,
        href: &str,
        framed: bool,
        now: Instant,
    ) -> Option<(Instant, CancellationToken)> {
        let usable =
            !self.gate.failed() && self.timed_out.as_deref() != Some(href) && serial > self.serial;
        let replaces = match &self.apply {
            None => true,
            Some(apply) => !framed && (apply.skin != skin || apply.href != href),
        };
        (usable && replaces).then(|| self.deliver(skin.to_owned(), href.to_owned(), now))
    }

    pub(super) fn begin_apply(
        &mut self,
        serial: u32,
        skin: &str,
        href: &str,
        expired: Channel<&'static str>,
        now: Instant,
    ) -> Option<String> {
        if self.gate.failed() || self.timed_out.as_deref() == Some(href) {
            let _ = expired.send(SkinApplyFailure::LOAD_TIMEOUT_MESSAGE);
            return None;
        }
        let apply = self.apply.as_mut()?;
        if serial <= self.serial || skin != apply.skin || href != apply.href || now >= apply.end {
            return None;
        }
        let id = NEXT_APPLY_ID.fetch_add(1, Ordering::Relaxed).to_string();
        self.serial = serial;
        apply.started = Some((id.clone(), expired));
        Some(id)
    }

    pub(super) fn expire_apply(&mut self, now: Instant) -> Option<Apply> {
        let apply = self.apply.take_if(|apply| now >= apply.end)?;
        self.timed_out = Some(apply.href.clone());
        Some(apply)
    }

    /// Complete only the native attempt that the document started.
    pub(super) fn finish_apply(
        &mut self,
        attempt_id: &str,
        href: Option<String>,
        now: Instant,
    ) -> bool {
        if self
            .apply
            .take_if(|apply| {
                now < apply.end
                    && href.as_ref().is_none_or(|href| href == &apply.href)
                    && apply
                        .started
                        .as_ref()
                        .is_some_and(|(id, _)| id == attempt_id)
            })
            .is_none()
        {
            return false;
        }
        if let Some(href) = href {
            self.gate.commit(href, now);
            return true;
        }
        false
    }
}
