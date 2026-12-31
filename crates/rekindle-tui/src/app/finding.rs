//! Finding a message in any conversation, and going to it. The Host searches
//! what is stored on this device; nothing is asked of anybody.

use rekindle_ipc::protocol::{CommunityRequest, IpcRequest, PinRequest};
use rekindle_types::search::{
    MessageSearch, SearchFilters, SearchHit, SearchResult, SearchScope, SearchSort,
    MAX_SEARCH_LIMIT,
};
use rekindle_types::subscription_events::ConversationRef;
use rekindle_workspace::target::Target;

use super::App;
use crate::jobs::After;
use crate::overlay::picker::{Choice, Does};
use crate::overlay::toast::Level;
use crate::pane::list::{Item, Row};
use crate::store::conversation::Loaded;
use crate::text::Safe;
use crate::words::finding as words;

/// A message being gone to. Its conversation may still have to open, and the
/// page that holds it to be loaded.
pub(super) struct Seeking {
    of: ConversationRef,
    message: String,
    /// Its conversation has been on screen: once it is left, so is this.
    there: bool,
}

impl App {
    /// Search every conversation for `text`.
    pub(super) fn search_everywhere(&mut self, text: &str) {
        let request = MessageSearch {
            query: text.to_owned(),
            filters: SearchFilters::default(),
            sort: SearchSort::Newest,
            limit: MAX_SEARCH_LIMIT,
            offset: 0,
        };
        let request = PinRequest::MessageSearch { request };
        let request = IpcRequest::Community(CommunityRequest::Pins(request));
        self.ask_social(request, After::Found);
    }

    /// Offer what the Host found, the newest first.
    pub(super) fn found(&mut self, answer: serde_json::Value) {
        let Ok(found) = serde_json::from_value::<SearchResult>(answer) else {
            self.say(Level::Warning, words::FOUND_UNREADABLE);
            return;
        };
        if found.hits.is_empty() {
            self.say(Level::Info, words::NOTHING);
            return;
        }
        let all = u32::try_from(found.hits.len()).is_ok_and(|count| count < MAX_SEARCH_LIMIT);
        let (mut rows, mut choices) = (Vec::new(), Vec::new());
        for (at, hit) in found.hits.into_iter().enumerate() {
            let of = self.conversation_of(&hit);
            let said = Safe::line(&hit.body);
            let does = self.go_to_hit(of.as_ref(), hit.message_id);
            let who = of.as_ref().map(|of| self.store.author(of, &hit.sender_key));
            let place = match &does {
                Ok(Does::Open(target, _)) => self.store.title(target),
                _ => None,
            };
            rows.push(Row {
                dim: does.is_err(),
                right: place.map_or_default(|name| name.as_str().to_owned()),
                detail: match &does {
                    Err(why) => Some(why.clone()),
                    Ok(_) => who.map(|who| who.as_str().to_owned()),
                },
                ..Row::new(Item::Entry(at), said.as_str())
            });
            choices.push(vec![Choice::new(said.as_str(), does)]);
        }
        if !all {
            rows.push(Row::note(words::only_newest(MAX_SEARCH_LIMIT)));
        }
        self.pick_with(words::FOUND, rows, choices);
    }

    /// The conversation `hit` is in, when this client knows it.
    fn conversation_of(&self, hit: &SearchHit) -> Option<ConversationRef> {
        let id = hit.conversation_id.as_str();
        let communities = || self.store.communities.iter().flatten();
        match hit.scope {
            SearchScope::Channel => communities()
                .find(|held| held.channel(id).is_some())
                .map(|held| ConversationRef::channel(&held.view.id, id)),
            SearchScope::Thread => communities()
                .find(|held| held.threads.contains_key(id))
                .map(|held| held.view.id.as_str())
                .or_else(|| {
                    let mut followed = self.store.followed.iter();
                    followed
                        .find(|held| held.thread_id == id)
                        .map(|held| held.community.as_str())
                })
                .map(|community| ConversationRef::thread(community, id)),
            SearchScope::Dm if self.store.group(id).is_some() => Some(ConversationRef::group(id)),
            SearchScope::Dm => Some(ConversationRef::dm(id)),
        }
    }

    fn go_to_hit(
        &self,
        of: Option<&ConversationRef>,
        message: Option<String>,
    ) -> Result<Does, String> {
        let of = of.ok_or(words::NOT_LISTED)?;
        let target = self.target_of(of).ok_or(words::NOT_LISTED)?;
        Ok(Does::Open(target, message))
    }

    /// Open `target`, and go to `message` in it when one is named.
    pub(super) fn open_at(&mut self, target: Target, message: Option<String>) {
        self.seeking = target
            .conversation()
            .zip(message)
            .map(|(of, message)| Seeking {
                of,
                message,
                there: false,
            });
        self.open(target, false);
    }

    /// Go on towards the message sought: to it once it is held, else a page
    /// further back.
    pub(super) fn seek(&mut self) {
        let here = self.conversation();
        let Some(seeking) = &mut self.seeking else {
            return;
        };
        if here.as_ref() != Some(&seeking.of) {
            if seeking.there {
                self.seeking = None;
            }
            return;
        }
        seeking.there = true;
        let of = seeking.of.clone();
        let Some(held) = self.store.conversation(&of) else {
            return;
        };
        if let Some(row) = held.find(&seeking.message) {
            let place = row.place.clone();
            self.seeking = None;
            self.on_timeline(|timeline, _| timeline.go_to(&place));
            return;
        }
        match held.loaded() {
            Loaded::More => {
                let need = self.store.older(&of);
                self.need(need.into_iter().collect());
            }
            Loaded::All => {
                self.seeking = None;
                self.say(Level::Info, words::GONE);
            }
            Loaded::Failed(_) => {
                self.seeking = None;
                self.say(Level::Warning, words::HISTORY_FAILED);
            }
            Loaded::Nothing | Loaded::Newest | Loaded::Older => {}
        }
    }
}
