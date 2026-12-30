//! Going to the next thing that waits for the user. The walk keeps no
//! queue: what waits is read from the store each time, and only the order
//! of the visits is remembered, so that no waiting thing is passed over
//! for another that is gone to again and again.

use rekindle_types::subscription_events::ConversationRef;

use super::App;
use crate::overlay::page::Page;
use crate::overlay::toast::Level;
use crate::pane::list::Move;
use crate::words::attention;

/// How many visits are remembered. The oldest is forgotten first, which
/// only makes it count as not visited.
pub(super) const MOST_VISITS: usize = 64;

/// The conversations the walk went to, the latest last.
#[derive(Debug, Default)]
pub(super) struct Visits(Vec<ConversationRef>);

impl Visits {
    /// How lately `of` was gone to: `None` when never, else larger for
    /// later.
    fn when(&self, of: &ConversationRef) -> Option<usize> {
        self.0.iter().position(|visited| visited == of)
    }

    fn visit(&mut self, of: ConversationRef) {
        self.0.retain(|visited| *visited != of);
        if self.0.len() >= MOST_VISITS {
            self.0.remove(0);
        }
        self.0.push(of);
    }

    /// Forget every visit: the conversations belong to what is no longer
    /// shown.
    pub(super) fn clear(&mut self) {
        self.0.clear();
    }

    /// The one of `waiting` to go to: one never gone to before any that
    /// was, then the one gone to longest ago; among those the most
    /// pressing, and then the conversation itself, so that the same
    /// state gives the same answer.
    pub(super) fn next<R: Ord>(
        &self,
        waiting: impl Iterator<Item = (R, ConversationRef)>,
    ) -> Option<(R, ConversationRef)> {
        waiting.min_by(|a, b| {
            self.when(&a.1)
                .cmp(&self.when(&b.1))
                .then_with(|| b.0.cmp(&a.0))
                .then_with(|| a.1.cmp(&b.1))
        })
    }
}

impl App {
    /// Go to the next conversation with something unread, and say why it
    /// was that one. With none, show the requests that wait; with none of
    /// those, say that nothing does.
    pub(super) fn next_attention(&mut self) {
        let here = self.conversation();
        let waiting = self
            .store
            .waiting()
            .filter(|(of, _)| Some(*of) != here.as_ref())
            .filter_map(|(of, unread)| Some((unread.badge()?.rank, of.clone())));
        let next = self.visits.next(waiting);
        let Some((target, of)) = next.and_then(|(_, of)| Some((self.target_of(&of)?, of))) else {
            if self.store.requests.is_empty() {
                self.say(Level::Info, attention::NOTHING);
            } else {
                self.show(Page::Friends);
            }
            return;
        };
        let again = self.visits.when(&of).is_some();
        self.visits.visit(of);
        self.open(target, false);
        self.on_timeline(|timeline, held| {
            timeline.go(Move::FirstUnread, held);
        });
        let why = if again {
            attention::STILL_UNREAD
        } else {
            attention::UNREAD
        };
        self.say(Level::Info, why);
    }
}

#[cfg(test)]
#[path = "attention_tests.rs"]
mod tests;
