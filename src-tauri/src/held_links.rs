//! Links this shell opens once the Host approved them. The webview never
//! opens one: it asks, the Host's gate reviews, and this shell opens what
//! the Host answers. A review is committed by a later call
//! (`commands::intent::intent_commit`), so the shell keeps, for each review
//! it is waiting on, how that review's answer carries its link. The record
//! is keyed by the review and read only for that review's own answer, as
//! xdg-desktop-portal keeps the URI on the request it answers
//! (`desktop-portal/open-uri.c`).

use std::collections::HashMap;

use parking_lot::Mutex;
use rekindle_types::dto::skin_run::SkinPressed;
use rekindle_types::dto::CommandError;
use rekindle_types::intent::IntentId;
use tauri_plugin_opener::OpenerExt as _;

/// The Host's name for the request whose answer is a link to open.
const LINK_OPEN: &str = "LinkOpen";

/// What was asked when the Host held a review, which says how the answer to
/// its commit is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    /// `LinkOpen` itself: the answer is the link.
    Link,
    /// A skin press: the answer is a [`SkinPressed`], which names the
    /// request the Host ran for it. Only a `LinkOpen` carries a link.
    Press,
}

/// The reviews this shell is waiting on.
#[derive(Default)]
pub struct HeldLinks(Mutex<HashMap<IntentId, Asked>>);

impl HeldLinks {
    /// The Host holds `review` for what was `asked`.
    pub fn held(&self, review: IntentId, asked: Asked) {
        self.0.lock().insert(review, asked);
    }

    /// The commit of `review` was answered with a fresh review, `again`: the
    /// facts changed, and the same action is now held under the new id.
    pub fn held_again(&self, review: IntentId, again: IntentId) {
        let mut held = self.0.lock();
        if let Some(asked) = held.remove(&review) {
            held.insert(again, asked);
        }
    }

    /// The commit of `review` was answered `value`: the link to open, when
    /// this shell asked for that review and its answer carries one.
    pub fn committed(&self, review: IntentId, value: &serde_json::Value) -> Option<String> {
        let asked = self.0.lock().remove(&review)?;
        link_in(asked, value)
    }

    /// `review` was cancelled or refused: nothing of it is waited for.
    pub fn dropped(&self, review: IntentId) {
        self.0.lock().remove(&review);
    }

    /// The identity is out: no review of it is left.
    pub fn clear(&self) {
        self.0.lock().clear();
    }
}

/// The link in the Host's answer to what was `asked`.
fn link_in(asked: Asked, value: &serde_json::Value) -> Option<String> {
    match asked {
        Asked::Link => value.as_str().map(str::to_owned),
        Asked::Press => match serde_json::from_value(value.clone()) {
            Ok(pressed) => pressed_link(&pressed).map(str::to_owned),
            Err(_) => None,
        },
    }
}

/// The link a press's answer carries, when the Host ran `LinkOpen` for it.
#[must_use]
pub fn pressed_link(pressed: &SkinPressed) -> Option<&str> {
    match pressed {
        SkinPressed::Requested { request, value } if request == LINK_OPEN => value.as_str(),
        SkinPressed::Requested { .. } | SkinPressed::Run(_) => None,
    }
}

/// Open `url`, which the Host approved and normalized, in the system
/// browser. The one opener.
///
/// # Errors
/// The system has nothing that opens it.
pub fn open(app: &tauri::AppHandle, url: &str) -> Result<(), CommandError> {
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| CommandError::internal(e.to_string()))
}

#[cfg(test)]
#[path = "held_links_tests.rs"]
mod tests;
