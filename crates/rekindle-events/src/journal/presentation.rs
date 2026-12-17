//! Delivery reports for live events that require a frontend handoff.

use std::collections::VecDeque;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use std::time::Duration;

use parking_lot::Mutex;
use rekindle_types::subscription_events::StreamFrame;
use tokio::sync::{mpsc, Notify};

#[derive(Default)]
pub(super) struct LivePresentation(Arc<DeliveryCount>);

#[derive(Default)]
struct DeliveryCount {
    state: Mutex<State>,
    changed: Notify,
    pending: AtomicUsize,
}

#[derive(Default)]
struct State {
    delivered: usize,
    closed: bool,
}

impl LivePresentation {
    pub(super) fn receipt(&self) -> FrontendReceipt {
        self.0.pending.fetch_add(1, Ordering::AcqRel);
        FrontendReceipt(Arc::clone(&self.0))
    }

    pub(super) fn start(&self, direct: usize) {
        self.0.state.lock().delivered += direct;
    }

    pub(super) async fn count(&self) -> usize {
        // A stalled frontend cannot hold authenticated ring ingress open.
        let _ = tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                let changed = self.0.changed.notified();
                if self.0.pending.load(Ordering::Acquire) == 0 {
                    break;
                }
                changed.await;
            }
        })
        .await;
        let mut state = self.0.state.lock();
        state.closed = true;
        state.delivered
    }
}

impl Drop for LivePresentation {
    fn drop(&mut self) {
        self.0.state.lock().closed = true;
    }
}

/// A single frontend's opportunity to deliver the live event.
pub struct FrontendReceipt(Arc<DeliveryCount>);

impl FrontendReceipt {
    /// Run the synchronous handoff and add successful recipients. Expired
    /// presentations are never handed off by a delayed frontend.
    pub fn deliver(self, send: impl FnOnce() -> usize) -> usize {
        let mut state = self.0.state.lock();
        if state.closed {
            tracing::debug!(operation = "live presentation", outcome = "handoff late");
            return 0;
        }
        let count = send();
        tracing::debug!(operation = "live presentation", windows = count, "handoff");
        state.delivered += count;
        count
    }
}

impl Drop for FrontendReceipt {
    fn drop(&mut self) {
        self.0.pending.fetch_sub(1, Ordering::AcqRel);
        self.0.changed.notify_one();
    }
}

pub(super) type PresentingFrame = (StreamFrame, Option<FrontendReceipt>);

/// An ordered frontend stream that accounts for delivery at its final hop.
pub struct PresentingStream {
    pub(super) first: VecDeque<StreamFrame>,
    pub(super) live: Option<mpsc::Receiver<PresentingFrame>>,
}

impl PresentingStream {
    /// The next frame and its delivery receipt, when the publisher needs one.
    pub async fn next(&mut self) -> Option<(StreamFrame, Option<FrontendReceipt>)> {
        if let Some(frame) = self.first.pop_front() {
            return Some((frame, None));
        }
        if let Some(delivery) = self.live.as_mut()?.recv().await {
            return Some(delivery);
        }
        self.live = None;
        Some((StreamFrame::InvalidSession, None))
    }
}
