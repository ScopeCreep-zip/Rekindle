//! Writing in the focused conversation, and keeping its draft with the Host.

use std::sync::Arc;

use rekindle_client::ClientError;
use rekindle_types::subscription_events::ConversationRef;
use rekindle_workspace::workspace::Change;

use super::App;
use crate::input::mode::Mode;
use crate::jobs::After;
use crate::overlay::toast::Level;
use crate::pane::composer::{Asked, Wanted};
use crate::pane::requests::typing;

impl App {
    /// Type `text` in the focused conversation. Writing in a pane keeps it.
    pub(super) fn write(&mut self, text: &str) {
        let Some(of) = self.conversation() else {
            return;
        };
        let wanted = self.composers.insert(&of, text);
        self.want(wanted);
        self.keep_focused();
        self.tell_typing();
    }

    /// Keep the focused pane, asked for once: more is typed before the answer
    /// is here, and the Host refuses to keep what is kept.
    pub(super) fn keep_focused(&mut self) {
        let browsed = self.focused().filter(|pane| !pane.kept).map(|pane| pane.id);
        if browsed == self.keeping {
            return;
        }
        self.keeping = browsed.filter(|_| self.attached.host().is_ok());
        if let Some(pane) = self.keeping {
            self.change(Change::Session(rekindle_workspace::session::Op::Keep(pane)));
        }
    }

    /// Tell the Host where text is being written, when that changed.
    pub(super) fn tell_typing(&mut self) {
        let now = self
            .conversation()
            .filter(|of| self.focus.mode() == Mode::Insert && !self.composers.is_empty(of));
        if now == self.typing {
            return;
        }
        let before = std::mem::replace(&mut self.typing, now.clone());
        let ended = before.and_then(|of| typing(&of, false));
        let begun = now.and_then(|of| typing(&of, true));
        let Ok(client) = self.attached.host() else {
            return;
        };
        let client = Arc::clone(client);
        for request in ended.into_iter().chain(begun) {
            self.jobs.ask(&client, request, After::Nothing);
        }
    }

    pub(super) fn want(&mut self, wanted: Vec<Wanted>) {
        for wanted in wanted {
            match wanted {
                Wanted::Explain(why) => self.say(Level::Warning, &why),
                Wanted::Ask(ask) => {
                    let after = After::Draft(ask.of.clone(), ask.asked);
                    match self.attached.host() {
                        Ok(client) => {
                            let client = Arc::clone(client);
                            self.jobs.ask(&client, ask.request, after);
                        }
                        // It is settled by the draft once the Host is back.
                        Err(_) => self.lost(&ask.of, ask.asked),
                    }
                }
            }
        }
    }

    fn lost(&mut self, of: &ConversationRef, asked: Asked) {
        let error = ClientError::ConnectionLost { request: "Draft" };
        let more = self.composers.answered(of, asked, Err(error));
        // An answer that is lost asks for nothing before the Host is back.
        debug_assert!(more.is_empty(), "a lost answer asked for more");
    }
}
