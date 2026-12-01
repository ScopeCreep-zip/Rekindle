//! The Host’s selected item for each window, shared by its actions and views.

use std::collections::BTreeMap;

use rekindle_types::dto::skin_run::SkinSelection;
use rekindle_types::dto::transfer::TransferTarget;

/// Each window's selection (`SkinSelectionSet`), by window label (lead
/// decision 48): a chat window's is its own peer, the buddy list's its
/// selected friend; one shared per kind would act on, and show the
/// capabilities of, another window's friend.
#[derive(Debug, Default)]
pub(crate) struct Selections(parking_lot::Mutex<BTreeMap<String, SkinSelection>>);

impl Selections {
    pub(crate) fn set(&self, window: &str, selection: Option<SkinSelection>) {
        let mut all = self.0.lock();
        match selection {
            Some(s) => all.insert(window.to_owned(), s),
            None => all.remove(window),
        };
    }

    /// The window's selected friend, when its selection is a friend.
    pub(crate) fn friend(&self, window: &str) -> Option<String> {
        match self.0.lock().get(window) {
            Some(SkinSelection::Friend { public_key }) => Some(public_key.clone()),
            _ => None,
        }
    }

    /// The window's selected transfer, when its selection is one.
    pub(crate) fn transfer(&self, window: &str) -> Option<(String, TransferTarget)> {
        match self.0.lock().get(window) {
            Some(SkinSelection::Transfer {
                attachment_id,
                target,
            }) => Some((attachment_id.clone(), target.clone())),
            _ => None,
        }
    }

    /// The window's selected game server, as (game id, `host:port`).
    pub(crate) fn server(&self, window: &str) -> Option<(u32, String)> {
        match self.0.lock().get(window) {
            Some(SkinSelection::Server { game_id, address }) => Some((*game_id, address.clone())),
            _ => None,
        }
    }

    /// The window's selected community, when its selection is one.
    pub(crate) fn community(&self, window: &str) -> Option<String> {
        match self.0.lock().get(window) {
            Some(SkinSelection::Community { community, .. }) => Some(community.clone()),
            _ => None,
        }
    }

    /// The window's selection.
    pub(crate) fn get(&self, window: &str) -> Option<SkinSelection> {
        self.0.lock().get(window).cloned()
    }

    /// The labels of the windows that have a selection.
    pub(crate) fn windows(&self) -> Vec<String> {
        self.0.lock().keys().cloned().collect()
    }
}
