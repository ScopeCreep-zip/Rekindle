//! Everything this client knows, once. Panes, bars and pickers draw from
//! here and keep no copy. Events change it; what an event does not carry is
//! asked for again as a [`Need`].

pub mod conversation;
mod events;
pub mod fetch;
pub mod message;
pub mod pictures;
pub mod waiting;

use std::collections::{BTreeMap, HashMap};

use rekindle_ipc::protocol::SessionEntry;
use rekindle_types::activity::ActivityListItem;
use rekindle_types::attention::Unread;
use rekindle_types::dto::community::{CommunityChannelView, CommunityMemberView, CommunityView};
use rekindle_types::dto::friends::{Friend, PendingRequest};
use rekindle_types::dto::group_dm::GroupDmView;
use rekindle_types::dto::identity::IdentityShown;
use rekindle_types::history_place::{HistoryCursor, HistoryPage};
use rekindle_types::subscription_events::{
    ConversationRef, OwnRouteDownSet, UnreadContext, UnreadIn, VoiceParticipant, VoiceScope,
};
use rekindle_types::thread::{FollowedThread, ThreadInfo};
use rekindle_workspace::target::{TabKey, Target};

use self::conversation::Conversation;
use self::fetch::{Arrived, Need};
use crate::text::Safe;
use crate::tokens::Glyph;
use crate::words::standing;

/// A community, and who and what is in it.
#[derive(Debug)]
pub struct Community {
    pub view: CommunityView,
    /// In the order the Host lists them; empty until asked for.
    pub members: Vec<CommunityMemberView>,
    /// Every thread seen, by its id.
    pub threads: HashMap<String, ThreadInfo>,
}

impl Community {
    #[must_use]
    pub fn channel(&self, id: &str) -> Option<&CommunityChannelView> {
        self.view.channels.iter().find(|channel| channel.id == id)
    }

    /// The channel `of` is, or is a thread of.
    #[must_use]
    pub fn channel_of(&self, of: &ConversationRef) -> Option<&CommunityChannelView> {
        match of {
            ConversationRef::Channel { channel, .. } => self.channel(channel),
            ConversationRef::Thread { thread, .. } => {
                self.channel(&self.threads.get(thread)?.channel_id)
            }
            ConversationRef::Dm { .. } | ConversationRef::GroupDm { .. } => None,
        }
    }
}

/// A voice room or call, as its events tell it.
#[derive(Debug, Clone, Default)]
pub struct Room {
    pub participants: Vec<VoiceParticipant>,
    pub speaking: Vec<String>,
    /// How loud each who speaks is, 0 to 4, once that was measured.
    pub levels: HashMap<String, u8>,
    pub muted: Vec<String>,
    pub deafened: Vec<String>,
}

impl Room {
    /// What stands beside `person`: that they are silenced, or how loud
    /// they are. Nobody is shown louder than was measured.
    #[must_use]
    pub fn mark(&self, person: &str) -> Glyph {
        let is = |who: &[String]| who.iter().any(|held| held == person);
        if is(&self.muted) || is(&self.deafened) {
            return Glyph::Silenced;
        }
        Glyph::Level(self.levels.get(person).copied().unwrap_or(0))
    }
}

/// The room we are in, and how.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InVoice {
    pub scope: VoiceScope,
    pub muted: bool,
    pub deafened: bool,
}

/// The network, as the status line shows it.
#[derive(Debug, Clone, Default)]
pub struct Network {
    pub attached: bool,
    /// 0 to 5.
    pub bars: u8,
    pub down: OwnRouteDownSet,
    pub paused: bool,
}

#[derive(Debug, Default)]
pub struct Store {
    pub me: Option<IdentityShown>,
    /// In the order the Host lists them. `None` until it answered, so that
    /// not loaded yet is never read as gone.
    pub communities: Option<Vec<Community>>,
    pub friends: Option<Vec<Friend>>,
    pub requests: Vec<PendingRequest>,
    pub groups: Option<Vec<GroupDmView>>,
    pub sessions: Vec<SessionEntry>,
    pub followed: Vec<FollowedThread>,
    /// Whether there are followed threads before the ones held.
    pub followed_cursor: Option<HistoryCursor>,
    /// What happened, the newest first.
    pub activity: Vec<ActivityListItem>,
    pub network: Network,
    /// The room we are in.
    pub in_voice: Option<InVoice>,
    /// The pictures of the messages on screen.
    pub pictures: pictures::Pictures,
    rooms: BTreeMap<String, Room>,
    conversations: HashMap<ConversationRef, Conversation>,
}

impl Store {
    /// What to ask for when a session opens. What is held may have missed
    /// something, and is shown until the answers come.
    #[must_use]
    pub fn opened(&mut self) -> Vec<Need> {
        for conversation in self.conversations.values_mut() {
            conversation.outdated();
        }
        vec![
            Need::Me,
            Need::Communities,
            Need::Friends,
            Need::Requests,
            Need::Groups,
            Need::Sessions,
            Need::Unread,
            Need::Followed(None),
            Need::Activity(None),
            Need::Status,
            Need::Bars,
        ]
    }

    #[must_use]
    pub fn community(&self, key: &str) -> Option<&Community> {
        self.communities
            .iter()
            .flatten()
            .find(|community| community.view.id == key)
    }

    fn community_mut(&mut self, key: &str) -> Option<&mut Community> {
        self.communities
            .iter_mut()
            .flatten()
            .find(|community| community.view.id == key)
    }

    #[must_use]
    pub fn friend(&self, key: &str) -> Option<&Friend> {
        self.friends
            .iter()
            .flatten()
            .find(|friend| friend.public_key == key)
    }

    #[must_use]
    pub fn group(&self, id: &str) -> Option<&GroupDmView> {
        self.groups
            .iter()
            .flatten()
            .find(|group| group.group_id == id)
    }

    #[must_use]
    pub fn thread(&self, community: &str, thread: &str) -> Option<&ThreadInfo> {
        self.community(community)?.threads.get(thread)
    }

    #[must_use]
    pub fn conversation(&self, of: &ConversationRef) -> Option<&Conversation> {
        self.conversations.get(of)
    }

    fn entry(&mut self, of: ConversationRef) -> &mut Conversation {
        self.conversations.entry(of).or_default()
    }

    /// What to ask for so that `target` can be shown. A pane that is drawn
    /// asks each time; nothing is asked for twice.
    #[must_use]
    pub fn show(&mut self, target: &Target) -> Vec<Need> {
        let mut needs = Vec::new();
        if let Some(of) = target.conversation() {
            if self.entry(of.clone()).ask_newest() {
                if let ConversationRef::Channel { community, channel } = &of {
                    needs.push(Need::Threads {
                        community: community.clone(),
                        channel: channel.clone(),
                    });
                }
                needs.push(Need::Page(of, None));
            }
        }
        let TabKey::Community(key) = target.tab() else {
            return needs;
        };
        if self
            .community(key.as_str())
            .is_some_and(|community| community.members.is_empty())
        {
            needs.push(Need::Members(key.into()));
        }
        needs
    }

    /// The page before the rows held of `of`, when there is one to ask for.
    #[must_use]
    pub fn older(&mut self, of: &ConversationRef) -> Option<Need> {
        let cursor = self.conversations.get_mut(of)?.ask_older()?;
        Some(Need::Page(of.clone(), Some(cursor)))
    }

    /// Our name for `author` of a message in `of`: never empty, and a short
    /// key when we know no name.
    #[must_use]
    pub fn author(&self, of: &ConversationRef, author: &str) -> Safe {
        let name = match of {
            ConversationRef::Channel { community, .. }
            | ConversationRef::Thread { community, .. } => self
                .member(community, author)
                .map(|member| member.display_name.as_str()),
            ConversationRef::Dm { .. } => self.person(author),
            ConversationRef::GroupDm { group_id } => self
                .group(group_id)
                .and_then(|group| group.members.iter().find(|member| member.key == author))
                .map(|member| member.label.as_str())
                .or_else(|| self.person(author)),
        };
        name.map(Safe::line)
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| Safe::line(&rekindle_client::fmt::abbreviate_key(author)))
    }

    #[must_use]
    pub fn member(&self, community: &str, pseudonym: &str) -> Option<&CommunityMemberView> {
        self.community(community)?
            .members
            .iter()
            .find(|member| member.pseudonym_key == pseudonym)
    }

    /// A friend's name, or ours.
    fn person(&self, key: &str) -> Option<&str> {
        if let Some(me) = self.me.as_ref().filter(|me| me.public_key == key) {
            return Some(&me.display_name);
        }
        self.friend(key).map(Friend::shown_name)
    }

    /// What a pane showing `target` is called. `None` while what names it has
    /// not loaded.
    #[must_use]
    pub fn title(&self, target: &Target) -> Option<Safe> {
        Some(match target {
            Target::Channel { community, channel } | Target::Voice { community, channel } => {
                let sign = if matches!(target, Target::Voice { .. }) {
                    '~'
                } else {
                    '#'
                };
                let held = self.community(community.as_str())?;
                Safe::line(&format!("{sign}{}", held.channel(channel.as_str())?.name))
            }
            Target::Thread { community, thread } => {
                let name = self
                    .thread(community.as_str(), thread.as_str())
                    .map(|thread| thread.name.as_str())
                    .or_else(|| {
                        self.followed
                            .iter()
                            .find(|followed| followed.thread_id == thread.as_str())
                            .and_then(|followed| followed.name.as_deref())
                    })?;
                Safe::line(&standing::thread(name))
            }
            Target::Members { community } => {
                let count = self.community(community.as_str())?.members.len();
                Safe::line(&standing::members(count))
            }
            Target::Direct { peer } => Safe::line(self.person(peer.as_str())?),
            Target::Group { group } => Safe::line(&self.group(group.as_str())?.name),
            Target::Threads => Safe::line(standing::THREADS),
            Target::Activity => Safe::line(standing::ACTIVITY),
            Target::Unreadable { .. } => Safe::line(standing::NOT_READABLE),
        })
    }

    #[must_use]
    pub fn unread(&self, of: &ConversationRef) -> Unread {
        self.conversations
            .get(of)
            .map_or_default(Conversation::unread)
    }

    /// What waits in `tab`: each conversation once, however many panes show
    /// it. A community counts its threads, which only count when followed.
    #[must_use]
    pub fn unread_in(&self, tab: &TabKey) -> Unread {
        self.conversations
            .iter()
            .filter(|(of, _)| match tab {
                TabKey::Home => of.community().is_none(),
                TabKey::Community(key) => of.community() == Some(key.as_str()),
            })
            .map(|(_, conversation)| conversation.unread())
            .sum()
    }

    /// Every conversation with something unread.
    pub fn waiting(&self) -> impl Iterator<Item = (&ConversationRef, Unread)> {
        self.conversations
            .iter()
            .map(|(of, conversation)| (of, conversation.unread()))
            .filter(|(_, unread)| *unread != Unread::default())
    }

    /// How many changes wait for a message not held, and how many gave way
    /// at the limit, over every conversation.
    #[must_use]
    pub fn early(&self) -> (usize, u64) {
        self.conversations
            .values()
            .map(Conversation::early)
            .fold((0, 0), |(waiting, dropped), (more, gone)| {
                (waiting + more, dropped.saturating_add(gone))
            })
    }

    #[must_use]
    pub fn room(&self, scope: &VoiceScope) -> Option<&Room> {
        self.rooms.get(scope.session_key())
    }

    /// Take an answer. Returns what it makes necessary.
    #[must_use]
    pub fn arrived(&mut self, arrived: Arrived) -> Vec<Need> {
        match arrived {
            Arrived::Me(me) => self.me = me,
            Arrived::Communities(views) => self.take_communities(views),
            Arrived::Members(key, members) => {
                if let Some(community) = self.community_mut(&key) {
                    community.members = members;
                }
            }
            Arrived::Threads(community, threads) => {
                if let Some(community) = self.community_mut(&community) {
                    let named = threads
                        .into_iter()
                        .map(|thread| (thread.id.clone(), thread));
                    community.threads.extend(named);
                }
            }
            Arrived::Friends(friends) => self.friends = Some(friends),
            Arrived::Requests(requests) => self.requests = requests,
            Arrived::Groups(groups) => self.groups = Some(groups),
            Arrived::Sessions(sessions) => self.sessions = sessions,
            Arrived::Unread(waiting) => {
                for conversation in self.conversations.values_mut() {
                    conversation.set_unread(Unread::default());
                }
                for count in waiting {
                    self.count(count);
                }
            }
            Arrived::Followed { older, page } => return self.take_followed(older, page),
            Arrived::Activity(entries) => self.take_activity(entries),
            Arrived::Status(status) => {
                self.network.attached = status.is_attached;
                self.network.paused = status.route_paused.is_some();
                self.network.down = status.own_route_down;
            }
            Arrived::Bars(bars) => self.network.bars = bars,
            Arrived::Page(of, page) => {
                if self.entry(of.clone()).take(page) {
                    return vec![Need::Page(of, None)];
                }
            }
        }
        Vec::new()
    }

    /// `need` was not answered, for this reason.
    pub fn failed(&mut self, need: &Need, why: &str) {
        if let Need::Page(of, _) = need {
            self.entry(of.clone()).failed(why);
        }
    }

    fn take_communities(&mut self, views: Vec<CommunityView>) {
        let mut held = self.communities.take().unwrap_or_default();
        self.communities = Some(
            views
                .into_iter()
                .map(|view| {
                    match held
                        .iter()
                        .position(|community| community.view.id == view.id)
                    {
                        Some(at) => Community {
                            view,
                            ..held.swap_remove(at)
                        },
                        None => Community {
                            view,
                            members: Vec::new(),
                            threads: HashMap::new(),
                        },
                    }
                })
                .collect(),
        );
    }

    fn take_followed(&mut self, older: bool, page: HistoryPage<FollowedThread>) -> Vec<Need> {
        match page {
            HistoryPage::Messages { epoch, messages } => {
                let full = messages.len() >= conversation::PAGE as usize;
                if !older {
                    self.followed.clear();
                }
                // A page is oldest first; the list shows the newest first.
                self.followed.extend(messages.into_iter().rev());
                self.followed_cursor =
                    self.followed
                        .last()
                        .filter(|_| full)
                        .map(|last| HistoryCursor {
                            epoch,
                            place: last.place.clone(),
                        });
                Vec::new()
            }
            HistoryPage::Reset => vec![Need::Followed(None)],
        }
    }

    /// Pages and events both bring entries, and one brought twice is one.
    fn take_activity(&mut self, entries: Vec<ActivityListItem>) {
        self.activity.extend(entries);
        self.activity
            .sort_by_key(|entry| std::cmp::Reverse(entry.id));
        self.activity.dedup_by_key(|entry| entry.id);
    }

    fn count(&mut self, UnreadIn { context, unread }: UnreadIn) {
        if let UnreadContext::Conversation(of) = context {
            if let ConversationRef::Thread { community, thread } = &of {
                let named = |held: &&mut FollowedThread| {
                    held.community == *community && held.thread_id == *thread
                };
                if let Some(followed) = self.followed.iter_mut().find(named) {
                    followed.unread = unread;
                }
            }
            self.entry(of).set_unread(unread);
        }
    }
}
