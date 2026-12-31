//! The Host's reviews, and its answers to what was asked of it.

use rekindle_client::attach;
use rekindle_client::{ClientError, Ran};
use rekindle_ipc::protocol::{IpcRequest, SessionEntry};
use rekindle_types::intent::{HeldReview, IntentReview};
use rekindle_types::subscription_events::ConversationRef;
use rekindle_types::thread::ForumPostCreated;
use rekindle_workspace::target::Target;

use super::answers::reason;
use super::{App, NOT_SENT};
use crate::jobs::After;
use crate::overlay::review::{Review, Verdict};
use crate::overlay::toast::Level;
use crate::overlay::Over;
use crate::words::asking as words;

/// The Host's code for a proof that was wrong: the review is still held.
const WRONG_PROOF: u32 = 401;

impl App {
    pub(super) fn end_review(&mut self, verdict: Option<Verdict>) {
        let Some(verdict) = verdict else {
            return;
        };
        let Some(Over::Review(review)) = self.focus.close() else {
            return;
        };
        match verdict {
            Verdict::Cancelled => self.cancel_review(*review),
            Verdict::Proved(proof) => {
                if let Some(client) = self.host() {
                    let after = review.after.unwrap_or(After::Nothing);
                    self.jobs.commit(&client, review.held, proof, after);
                } else if let Some(After::Submitted { prompt, .. }) = review.after {
                    self.finish_submitted(prompt, Some(words::NOT_CONFIRMED));
                }
            }
        }
    }

    pub(super) fn cancel_review(&mut self, review: Review) {
        let request = IpcRequest::IntentCancel {
            intent_id: review.held.intent_id,
        };
        self.ask(request, After::Nothing);
        if let Some(after) = review.after {
            // What waited for it goes on as if it was refused.
            let refused = ClientError::Daemon {
                code: 0,
                message: NOT_SENT.to_owned(),
                remediation: None,
            };
            match after {
                After::Draft(of, asked) => {
                    let wanted = self.composers.answered(&of, asked, Err(refused));
                    self.want(wanted);
                }
                After::Submitted { prompt, .. } => self.finish_submitted(prompt, Some(NOT_SENT)),
                After::Nothing
                | After::Say(_)
                | After::Thread(_)
                | After::Post(_)
                | After::Voice(_)
                | After::Session
                | After::Link
                | After::Found
                | After::Invite
                | After::Group
                | After::Community
                | After::Joined
                | After::Unlock => {}
            }
        }
    }

    /// The reviews the Host holds now. One on screen that is still held stays,
    /// with whatever proof was typed.
    pub(super) fn held(&mut self, reviews: Vec<HeldReview>) {
        let is_held = |review: &IntentReview| {
            reviews
                .iter()
                .any(|held| held.review.intent_id == review.intent_id)
        };
        self.focus.close_where(|over| {
            matches!(over, Over::Review(review) if review.after.is_none() && !is_held(&review.held))
        });
        let shown = self
            .focus
            .overlays()
            .any(|over| matches!(over, Over::Review(_)));
        if let Some(next) = reviews.into_iter().next().filter(|_| !shown) {
            self.review(next.review, None);
        }
    }

    pub(super) fn answered(
        &mut self,
        after: After,
        result: Result<Ran, ClientError>,
        review: Option<Box<IntentReview>>,
    ) {
        let result = match (result, review) {
            (Err(ClientError::IntentRequired(review)), _) => {
                self.review(*review, Some(after));
                return;
            }
            (Err(ClientError::Daemon { code, message, .. }), Some(review))
                if code == WRONG_PROOF =>
            {
                self.say(Level::Warning, &message);
                self.review(*review, Some(after));
                return;
            }
            (result, _) => result,
        };
        let after = match after {
            After::Submitted { prompt, next } => {
                let error = result.as_ref().err().map(reason);
                self.finish_submitted(prompt, error.as_deref());
                *next
            }
            after => after,
        };
        if let After::Draft(of, asked) = after {
            let wanted = self
                .composers
                .answered(&of, asked, result.map(|ran| ran.data));
            self.want(wanted);
            return;
        }
        let ran = match result {
            Ok(ran) => ran,
            Err(error) if matches!(after, After::Unlock) => {
                self.login.refused(reason(&error));
                return;
            }
            Err(error) => {
                self.say(Level::Error, &reason(&error));
                return;
            }
        };
        if let Some(undo) = &ran.undo {
            self.say(Level::Done, &words::undo(undo.id.0));
        }
        match after {
            After::Say(text) => self.say(Level::Done, text),
            After::Voice(voice) => self.store.in_voice = voice,
            After::Thread(community) => {
                let thread = serde_json::from_value::<String>(ran.data).ok();
                self.open_thread(&community, thread);
            }
            After::Post(community) => {
                let post = serde_json::from_value::<ForumPostCreated>(ran.data).ok();
                self.open_thread(&community, post.map(|post| post.thread_id));
            }
            After::Session => {
                if let Ok(session) = serde_json::from_value::<SessionEntry>(ran.data) {
                    self.leave();
                    self.switch_destination(None);
                    self.attached.step(attach::Event::Show(session.id));
                }
            }
            After::Link => match serde_json::from_value::<String>(ran.data) {
                Ok(address) => self.hand_to_browser(address),
                Err(_) => self.say(Level::Warning, crate::words::fault::NO_ADDRESS),
            },
            After::Invite => self.invited(ran.data),
            After::Found => self.found(ran.data),
            After::Group => self.group_made(ran.data),
            After::Community => self.community_made(ran.data),
            After::Joined => self.community_joined(ran.data),
            After::Nothing | After::Unlock | After::Draft(..) => {}
            After::Submitted { .. } => {
                unreachable!("submitted forms are unwrapped before dispatch")
            }
        }
        self.refresh_pages(|_| true);
    }

    fn open_thread(&mut self, community: &str, thread: Option<String>) {
        let of = thread.map(|thread| ConversationRef::thread(community, &thread));
        if let Some(target) = of.and_then(|of| Target::try_from(&of).ok()) {
            self.open(target, false);
        }
    }
}
