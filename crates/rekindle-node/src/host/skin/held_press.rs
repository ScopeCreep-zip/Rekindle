//! A press whose action is a feature is answered as a press
//! ([`SkinPressed::Requested`]), also when the feature's request was held
//! for review and ran at its commit. The window that pressed waits on one
//! call through the whole review, so both ends of it are one type.
//!
//! The gate holds the feature's request and knows nothing of the press. So
//! the Host notes which reviews a press began, by the review's id, and the
//! commit of one of those is answered as the press.

use std::collections::HashMap;

use rekindle_ipc::protocol::IpcResponse;
use rekindle_types::dto::skin_run::SkinPressed;
use rekindle_types::intent::IntentId;

/// The reviews a press began, each with the name of the request it holds.
/// Kept until the identity locks: a commit sent twice is answered twice,
/// alike.
#[derive(Default)]
pub(crate) struct HeldPresses(parking_lot::Mutex<HashMap<IntentId, &'static str>>);

impl HeldPresses {
    /// `answered` to a press that became the request named `request`, or to
    /// the commit of its review: a success as the press's answer, and a
    /// review (the first, or one asked again under another id) noted for
    /// its commit.
    pub(crate) fn pressed(&self, request: &'static str, answered: IpcResponse) -> IpcResponse {
        if let IpcResponse::IntentRequired(review) = &answered {
            self.0.lock().insert(review.intent_id, request);
        }
        requested(request, answered)
    }

    /// The request the review `intent` holds, when a press began it. Asked
    /// before the commit runs: a commit that locks the identity (logging
    /// off) clears this on its way, and is a press's answer all the same.
    pub(crate) fn request_of(&self, intent: IntentId) -> Option<&'static str> {
        self.0.lock().get(&intent).copied()
    }

    /// The review `intent` was cancelled: nothing will commit it.
    pub(crate) fn cancelled(&self, intent: IntentId) {
        self.0.lock().remove(&intent);
    }

    /// The identity locks: the gate holds none of its reviews any more.
    pub(crate) fn clear(&self) {
        self.0.lock().clear();
    }
}

/// A success of the request named `request`, as a press's answer; any other
/// response unchanged.
fn requested(request: &'static str, answered: IpcResponse) -> IpcResponse {
    match answered {
        IpcResponse::Ok {
            data,
            reversibility,
            undo,
        } => {
            let pressed = SkinPressed::Requested {
                request: request.to_owned(),
                value: data,
            };
            match serde_json::to_value(&pressed) {
                Ok(data) => IpcResponse::Ok {
                    data,
                    reversibility,
                    undo,
                },
                Err(e) => IpcResponse::error(500, format!("a press's answer: {e}")),
            }
        }
        other => other,
    }
}

#[cfg(test)]
#[path = "held_press_tests.rs"]
mod tests;
