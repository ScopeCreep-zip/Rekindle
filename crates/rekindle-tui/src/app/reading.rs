//! What was on screen while the user looked, told to the Host.

use std::sync::Arc;
use std::time::Duration;

use rekindle_types::read_position::MessageRef;
use rekindle_types::subscription_events::ConversationRef;
use tokio::time::Instant;

use super::App;
use crate::jobs::After;
use crate::pane::requests;
use crate::shell::strip::Strip;

/// How long what was read waits, so that scrolling is one request.
const READ_EVERY: Duration = Duration::from_secs(1);

impl App {
    /// Collect what the last frame showed to its end.
    pub(super) fn note_read(&mut self) {
        if !self.watched || self.attached.host().is_err() || self.tabs.active.is_some() {
            return;
        }
        let (Some(workspace), Some(view)) = (self.workspace(), self.view()) else {
            return;
        };
        let strip = Strip::of(view, workspace, self.screen.stage);
        let mut seen: Vec<(ConversationRef, Vec<MessageRef>)> = Vec::new();
        // A line that the edge cuts was not read.
        for (id, _) in strip.whole() {
            let Some(of) = workspace
                .session()
                .pane(id)
                .and_then(|pane| crate::pane::conversation(&pane.target, &self.store))
            else {
                continue;
            };
            if self.left_unread.as_ref() == Some(&of)
                || self.store.unread(&of) == rekindle_types::attention::Unread::default()
            {
                continue;
            }
            let (Some(pane), Some(held)) = (view.peek(id), self.store.conversation(&of)) else {
                continue;
            };
            let rows = pane.timeline.seen(held);
            seen.push((
                of,
                rows.into_iter()
                    .filter_map(super::super::store::message::Message::reference)
                    .collect(),
            ));
        }
        for (of, rows) in seen {
            if !rows.is_empty() && self.reported.get(&of) != Some(&rows) {
                self.read.insert(of, rows);
                self.read_due
                    .get_or_insert_with(|| Instant::now() + READ_EVERY);
            }
        }
    }

    pub(super) fn report_read(&mut self) {
        self.read_due = None;
        let Ok(client) = self.attached.host() else {
            return;
        };
        let client = Arc::clone(client);
        for (of, rows) in self.read.drain() {
            self.jobs
                .ask(&client, requests::seen(&of, &rows), After::Nothing);
            self.reported.insert(of, rows);
        }
    }
}
