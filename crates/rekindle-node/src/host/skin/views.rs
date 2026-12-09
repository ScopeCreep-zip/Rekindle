//! The views each skin window shows and the matching local search scope.

use std::collections::BTreeMap;

use rekindle_types::dto::local_search::LocalSearchScope;
use rekindle_types::dto::skin_action::EngineView;
use rekindle_types::dto::skin_run::{ShellOp, SkinRun};

use super::actions::Selections;

/// The last `ShowView` the Host admitted for each window (SK2-G §8). A
/// view switch pressed in a popup belongs to its launcher ([`super::actions::addressed`]).
#[derive(Debug, Default)]
pub(crate) struct Views(parking_lot::Mutex<BTreeMap<String, EngineView>>);

impl Views {
    /// Record the view `run` shows: in `elsewhere`'s window when it was
    /// handed on, else in `window`, the window pressed.
    pub(crate) fn record(
        &self,
        window: &str,
        run: &SkinRun,
        elsewhere: Option<&(String, ShellOp)>,
    ) {
        let (shown_in, op) = match (elsewhere, run) {
            (Some((to, op)), _) => (to.as_str(), op),
            (None, SkinRun::Shell(op)) => (window, op),
            (None, _) => return,
        };
        if let ShellOp::ShowView(view) = op {
            self.0.lock().insert(shown_in.to_owned(), *view);
        }
    }

    /// What `SearchFor` pressed in `window` searches. A chat window
    /// (`chat-g<group id>`, or `chat-…` whose selection is its own peer,
    /// lead decision 48) searches its conversation; any other window the
    /// view it (or, for a popup, its `launcher`) shows. The buddy list's
    /// skin tree reports its view with the press because it can page locally.
    /// `None` for a view with nothing local
    /// to search yet (the pictures and videos, plan E7.2 G14).
    pub(crate) fn scope(
        &self,
        window: &str,
        launcher: Option<&str>,
        selections: &Selections,
        view: Option<EngineView>,
    ) -> Option<LocalSearchScope> {
        let owner = launcher.unwrap_or(window);
        if let Some(chat) = owner.strip_prefix("chat-") {
            let conversation_id = match chat.strip_prefix('g') {
                Some(group) => group.to_owned(),
                None => selections.friend(owner)?,
            };
            return Some(LocalSearchScope::Conversation { conversation_id });
        }
        let shown = view
            .filter(|_| owner == "buddy-list")
            .or_else(|| self.0.lock().get(owner).copied());
        match shown.unwrap_or(EngineView::Friends) {
            EngineView::Servers => Some(LocalSearchScope::Servers),
            EngineView::Files => Some(LocalSearchScope::Files),
            EngineView::Videos | EngineView::Screenshots => None,
            EngineView::Home
            | EngineView::Friends
            | EngineView::Chats
            | EngineView::ChatRooms
            | EngineView::Notifications
            | EngineView::Options
            | EngineView::Help
            | EngineView::InviteUsersToRoom
            | EngineView::Communities => Some(LocalSearchScope::Friends),
        }
    }
}
