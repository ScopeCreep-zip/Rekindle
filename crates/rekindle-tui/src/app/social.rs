//! Coming together: a link from someone, a new group, a new community and
//! an invite to one. The Host reviews and does each; what is here gathers
//! what it needs and goes on to what it made.

use rekindle_ipc::protocol::{disappearing, friend, group_dm, IpcRequest, LifecycleRequest};
use rekindle_types::dto::community::{CommunityCreated, CommunityInviteCreated, CommunityJoined};
use rekindle_types::group_dm::{MAX_MEMBERS, MIN_MEMBERS};
use rekindle_types::invite::DeepLink;
use rekindle_types::subscription_events::ConversationRef;
use rekindle_workspace::target::Target;

use super::App;
use crate::jobs::After;
use crate::overlay::picker::{Choice, Does};
use crate::overlay::prompt::Asking;
use crate::overlay::toast::Level;
use crate::overlay::Over;
use crate::pane::list::{Item, Row};
use crate::store::fetch::lifecycle;
use crate::text::Safe;
use crate::tokens::Glyph;
use crate::words::asking as words;
use crate::words::{Act, Moment};

/// The friends a new group begins with, at least and at most: the Host's
/// bounds, without the profile that makes it.
const FEWEST_FRIENDS: usize = MIN_MEMBERS - 1;
const MOST_FRIENDS: usize = MAX_MEMBERS - 1;
/// How long an invite to a community is good for, in seconds.
const INVITE_LASTS: u64 = 7 * 24 * 60 * 60;

impl App {
    /// Ask for what a form on top was filled in for. Until it is answered
    /// the form waits, and a refusal leaves it as it was written.
    pub(super) fn ask_social(&mut self, request: IpcRequest, after: After) {
        let after = match self.focus.top() {
            Some(Over::Prompt(prompt)) if prompt.pending => After::Submitted {
                prompt: prompt.id,
                next: Box::new(after),
            },
            _ => after,
        };
        match self.attached.host() {
            Ok(client) => self
                .jobs
                .ask(&std::sync::Arc::clone(client), request, after),
            Err(error) => {
                let why = error.to_string();
                if let After::Submitted { prompt, .. } = after {
                    self.finish_submitted(prompt, Some(&why));
                }
                self.say(Level::Warning, &why);
            }
        }
    }

    /// `text` is no answer to what was asked, and `why`. The form that waits
    /// is still there to be put right.
    fn answer_refused(&mut self, asking: Asking, text: &str, why: &str) {
        match self.focus.top() {
            Some(Over::Prompt(prompt)) if prompt.pending => {
                prompt.pending = false;
                prompt.error = Some(why.to_owned());
            }
            _ => self.ask_again(asking, text, why),
        }
    }

    pub(super) fn rename_group(&mut self, group_id: String, name: &str) {
        let rename = group_dm::Rename {
            group_id,
            name: name.to_owned(),
        };
        let done = After::Say(Act::Other.at(Moment::Worked));
        self.ask_social(IpcRequest::from(rename), done);
    }

    /// Have the messages of `conversation` disappear after the time `text`
    /// says.
    pub(super) fn set_timer(&mut self, conversation: String, text: &str) {
        let Some(seconds) = rekindle_types::disappearing::parse(text) else {
            self.answer_refused(Asking::Timer(conversation), text, words::NOT_A_TIMER);
            return;
        };
        let set = disappearing::Set {
            conversation,
            seconds,
        };
        let done = After::Say(Act::Other.at(Moment::Worked));
        self.ask_social(IpcRequest::from(set), done);
    }

    /// Do what a pasted link is for. One that is for nothing here is said to
    /// be, and is still there to be put right.
    pub(super) fn use_link(&mut self, text: &str) {
        let (request, after) = match DeepLink::parse(text) {
            Ok(DeepLink::Add(_)) => (
                IpcRequest::from(friend::AddFromCode {
                    code: text.to_owned(),
                    message: String::new(),
                }),
                After::Say(words::ASKED_FRIEND),
            ),
            Ok(DeepLink::FriendInvite(invite)) => (
                IpcRequest::from(friend::AddFromInvite { invite }),
                After::Say(words::ASKED_FRIEND),
            ),
            Ok(DeepLink::CommunityInvite(_)) => (
                lifecycle(LifecycleRequest::CommunityJoin {
                    invite: text.to_owned(),
                }),
                After::Joined,
            ),
            Ok(DeepLink::Pairing) => {
                self.answer_refused(Asking::Link, text, words::PAIRING_LINK);
                return;
            }
            Err(why) => {
                self.answer_refused(Asking::Link, text, &why.to_string());
                return;
            }
        };
        self.ask_social(request, after);
    }

    /// Choose who a new group begins with. Whoever was chosen for one that
    /// was not made is still chosen, unless the Host cannot add them now.
    pub(super) fn gather(&mut self) {
        let friends = self.store.friends.as_deref().unwrap_or_default();
        self.gathered.retain(|key| {
            friends
                .iter()
                .any(|friend| friend.public_key == *key && friend.group_dm_block.is_none())
        });
        let (rows, choices) = self.gathering();
        self.pick_with(words::GATHER_WHOM, rows, choices);
    }

    /// Take a friend into the group being gathered, or out of it.
    pub(super) fn gather_one(&mut self, friend: &str) {
        match self.gathered.iter().position(|held| held == friend) {
            Some(at) => drop(self.gathered.remove(at)),
            None if self.gathered.len() == MOST_FRIENDS => {
                return self.say(Level::Info, &words::gather_many(MOST_FRIENDS));
            }
            None => self.gathered.push(friend.to_owned()),
        }
        let (rows, choices) = self.gathering();
        if let Some(Over::Picker(picker)) = self.focus.top() {
            picker.listing.fill(rows, choices);
        }
    }

    /// Going on, then every friend, the ones chosen marked. The order does
    /// not change with what is chosen, so the cursor stays where it is.
    fn gathering(&self) -> (Vec<Row>, Vec<Vec<Choice>>) {
        let count = self.gathered.len();
        let go_on = if count < FEWEST_FRIENDS {
            Err(words::gather_few(FEWEST_FRIENDS))
        } else {
            Ok(Does::Prompt(Asking::Group(self.gathered.clone())))
        };
        let mut rows = vec![Row {
            dim: go_on.is_err(),
            right: words::gathered(count),
            detail: go_on.as_ref().err().cloned(),
            ..Row::new(Item::Entry(0), words::GATHER_DONE)
        }];
        let mut choices = vec![vec![Choice::new(words::GATHER_DONE, go_on)]];
        // One the Host cannot add is there with its reason, never left out.
        for friend in self.store.friends.iter().flatten() {
            let name = Safe::line(friend.shown_name());
            let chosen = self.gathered.contains(&friend.public_key);
            let refused = friend.group_dm_block.clone();
            rows.push(Row {
                dim: refused.is_some(),
                detail: refused.clone(),
                mark: Some(if chosen {
                    Glyph::Selected
                } else {
                    Glyph::Unselected
                }),
                ..Row::new(Item::Entry(choices.len()), name.as_str())
            });
            let gather = Does::Gather(friend.public_key.clone());
            choices.push(vec![Choice::new(
                name.as_str(),
                refused.map_or(Ok(gather), Err),
            )]);
        }
        (rows, choices)
    }

    pub(super) fn make_group(&mut self, name: &str, members: Vec<String>) {
        let create = group_dm::Create {
            name: name.to_owned(),
            members,
            origin_peer: None,
        };
        self.ask_social(IpcRequest::from(create), After::Group);
    }

    /// The Host made the group: go to it.
    pub(super) fn group_made(&mut self, answer: serde_json::Value) {
        let id = serde_json::from_value::<String>(answer).ok();
        let target = id.and_then(|id| Target::try_from(&ConversationRef::group(&id)).ok());
        match target {
            Some(target) => {
                self.gathered.clear();
                self.open(target, false);
            }
            None => self.say(Level::Warning, words::GROUP_UNREADABLE),
        }
    }

    pub(super) fn make_community(&mut self, name: &str) {
        let create = lifecycle(LifecycleRequest::CommunityCreate {
            name: name.to_owned(),
            description: String::new(),
            approval_required: false,
            co_creators: Vec::new(),
        });
        self.ask_social(create, After::Community);
    }

    pub(super) fn community_made(&mut self, answer: serde_json::Value) {
        match serde_json::from_value::<CommunityCreated>(answer) {
            Ok(community) => {
                if community.pending_co_creators.is_empty() {
                    self.open_community(&community.anchor);
                    self.say(Level::Done, words::COMMUNITY_MADE);
                } else {
                    self.say(Level::Info, words::COMMUNITY_WAITS);
                }
            }
            Err(_) => self.say(Level::Warning, words::COMMUNITY_UNREADABLE),
        }
    }

    pub(super) fn community_joined(&mut self, answer: serde_json::Value) {
        match serde_json::from_value::<CommunityJoined>(answer) {
            Ok(community) => {
                self.open_community(&community.anchor);
                if community.pending {
                    self.say(Level::Info, words::JOIN_WAITS);
                } else {
                    self.say(Level::Done, words::ASKED_JOIN);
                }
            }
            Err(_) => self.say(Level::Warning, words::JOIN_UNREADABLE),
        }
    }

    /// Make an invite for one person to `community`.
    pub(super) fn invite(&mut self, community: String) {
        let create = lifecycle(LifecycleRequest::InviteCreate {
            community,
            max_uses: 1,
            expires_seconds: Some(INVITE_LASTS),
        });
        self.ask(create, After::Invite);
    }

    /// The Host made the invite: its link goes where copied text goes.
    pub(super) fn invited(&mut self, answer: serde_json::Value) {
        match serde_json::from_value::<CommunityInviteCreated>(answer) {
            Ok(invite) => self.copy(&invite.url),
            Err(_) => self.say(Level::Warning, crate::words::fault::NO_ADDRESS),
        }
    }
}
