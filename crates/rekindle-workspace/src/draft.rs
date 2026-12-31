//! The composer of one conversation: what is typed, and the copy the Host
//! holds of it.
//!
//! The Host empties its draft in the transaction that queues the message, so
//! the draft says whether it was sent. A composer that lost an answer reads the
//! draft: still at the revision it sent, it was not sent; past it and empty, it
//! was.
//!
//! One request is out at a time. After each answer [`Composer::go_on`] asks
//! for whatever still separates the Host's copy from this one.

use rekindle_types::draft::{Draft, DraftSaved, StoredDraft};

use crate::step::Step;

/// What is said when two texts meet in one composer.
const ALSO_TYPED: &str = "this draft was also typed in another window; both texts are here";

/// The request whose answer is awaited.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Asked {
    Save(Draft),
    Send,
    Read,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Composer {
    /// What the user sees and edits.
    text: Draft,
    /// What the user sent and the Host has not taken yet.
    submitted: Option<Draft>,
    /// The Host's copy, as last known.
    held: StoredDraft,
    /// The newest revision an event named, until the copy is read.
    named: Option<u64>,
    asked: Option<Asked>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComposerEvent {
    /// The user changed the text, caret or reply; clearing it is a change too.
    Edited(Draft),
    /// The user asked to send.
    Submitted,
    Saved(DraftSaved),
    /// The Host queued the message.
    Sent,
    /// The Host refused the request, in its own words.
    Refused(String),
    /// No answer came, or the Host's draft is not at the revision sent.
    Unanswered,
    /// The draft as the Host holds it.
    Read(StoredDraft),
    /// `WorkspaceEvent::DraftChanged`; `u64::MAX` when the revision is not
    /// known, so that the draft is read whatever it is: the conversation was
    /// opened, or events were missed.
    Changed(u64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComposerEffect {
    /// Store `draft`, made from the copy at revision `from`.
    Save { from: u64, draft: Draft },
    /// Send `draft`, which the Host holds at this revision.
    Send { revision: u64, draft: Draft },
    /// Read the stored draft.
    Read,
    /// Tell the user.
    Explain(String),
}

type Next = Step<Composer, ComposerEffect>;

/// `first`, then `later` on a line of its own, the caret at the end.
fn joined(mut first: Draft, later: Draft) -> Draft {
    if first.is_empty() || first.says_the_same(&later) {
        return later;
    }
    if !later.text.is_empty() {
        first.text.push('\n');
        first.text.push_str(&later.text);
    }
    first.reply_to = first.reply_to.or(later.reply_to);
    first.caret = u32::try_from(first.text.chars().count()).unwrap_or(u32::MAX);
    first
}

impl Composer {
    /// The text the user is editing.
    #[must_use]
    pub const fn text(&self) -> &Draft {
        &self.text
    }

    /// Whether something the user sent has not been taken yet.
    #[must_use]
    pub const fn is_sending(&self) -> bool {
        self.submitted.is_some()
    }

    pub fn step(mut self, event: ComposerEvent) -> Next {
        match event {
            ComposerEvent::Edited(text) => {
                self.text = text;
                self.go_on()
            }
            ComposerEvent::Submitted => {
                // One at a time keeps a conversation's messages in order.
                if self.submitted.is_none() && self.text.is_sendable() {
                    self.submitted = Some(std::mem::take(&mut self.text));
                }
                self.go_on()
            }
            ComposerEvent::Changed(revision) => {
                self.named = Some(revision);
                self.go_on()
            }
            ComposerEvent::Saved(DraftSaved::At(revision)) => {
                if let Some(Asked::Save(draft)) = self.asked.take() {
                    self.held = StoredDraft { draft, revision };
                }
                self.go_on()
            }
            ComposerEvent::Saved(DraftSaved::Stale(stored)) => self.met(stored),
            ComposerEvent::Sent => {
                let emptied = StoredDraft {
                    draft: Draft::default(),
                    revision: self.held.revision + 1,
                };
                self.taken(emptied)
            }
            ComposerEvent::Refused(reason) => self.refused(reason),
            ComposerEvent::Unanswered => Step::to(self).with(ComposerEffect::Read),
            ComposerEvent::Read(stored) => self.read(stored),
        }
    }

    /// Ask for the next thing that separates the Host's copy from this one,
    /// unless an answer is still awaited.
    fn go_on(mut self) -> Next {
        if self.asked.is_some() {
            return Step::to(self);
        }
        if self
            .named
            .take()
            .is_some_and(|named| named > self.held.revision)
        {
            self.asked = Some(Asked::Read);
            return Step::to(self).with(ComposerEffect::Read);
        }
        let wanted = self.submitted.as_ref().unwrap_or(&self.text);
        if !wanted.says_the_same(&self.held.draft) {
            let (from, draft) = (self.held.revision, wanted.clone());
            self.asked = Some(Asked::Save(draft.clone()));
            return Step::to(self).with(ComposerEffect::Save { from, draft });
        }
        if self.submitted.is_some() {
            let StoredDraft { draft, revision } = self.held.clone();
            self.asked = Some(Asked::Send);
            return Step::to(self).with(ComposerEffect::Send { revision, draft });
        }
        Step::to(self)
    }

    /// The Host has the message, and `emptied` is what is left of its draft.
    fn taken(mut self, emptied: StoredDraft) -> Next {
        self.submitted = None;
        self.held = emptied;
        self.asked = None;
        self.go_on()
    }

    /// The Host holds another copy than the one ours was made from. Nothing
    /// is sent until the user has seen both texts.
    fn met(mut self, theirs: StoredDraft) -> Next {
        let ours = joined(
            self.submitted.take().unwrap_or_default(),
            std::mem::take(&mut self.text),
        );
        let both =
            !ours.is_empty() && !theirs.draft.is_empty() && !ours.says_the_same(&theirs.draft);
        self.text = joined(theirs.draft.clone(), ours);
        self.held = theirs;
        self.asked = None;
        let next = self.go_on();
        if both {
            return next.with(ComposerEffect::Explain(ALSO_TYPED.to_owned()));
        }
        next
    }

    fn refused(mut self, reason: String) -> Next {
        let asked = self.asked.take();
        if let Some(sent) = self.submitted.take() {
            self.text = joined(sent, std::mem::take(&mut self.text));
        }
        // A save that failed is tried again with the next change, not at once.
        let next = match asked {
            Some(Asked::Send) => self.go_on(),
            Some(Asked::Save(_) | Asked::Read) | None => Step::to(self),
        };
        next.with(ComposerEffect::Explain(reason))
    }

    fn read(mut self, stored: StoredDraft) -> Next {
        let asked = self.asked.take();
        if stored.revision <= self.held.revision {
            // What was asked for did not happen; `go_on` asks again.
            return self.go_on();
        }
        match asked {
            Some(Asked::Send) if stored.draft.is_empty() => self.taken(stored),
            Some(Asked::Send) => {
                // They typed on from what we sent, so theirs holds it.
                self.submitted = None;
                self.met(stored)
            }
            Some(Asked::Save(draft)) if draft.says_the_same(&stored.draft) => {
                self.held = stored;
                self.go_on()
            }
            Some(Asked::Save(_) | Asked::Read) | None => {
                if self.submitted.is_none() && self.text.says_the_same(&self.held.draft) {
                    // Nothing was typed here since: show theirs.
                    self.text = Draft::default();
                }
                self.met(stored)
            }
        }
    }
}

#[cfg(test)]
#[path = "draft_tests.rs"]
mod tests;
