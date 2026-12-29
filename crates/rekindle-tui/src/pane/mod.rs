//! A pane: this client's place in a target, and the one way each target is
//! drawn. What the target holds is in the store.

pub mod composer;
pub mod conversation;
pub mod editor;
pub mod list;
pub mod requests;
pub mod timeline;

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use rekindle_client::fmt::format_time_short;
use rekindle_types::attention::Unread;
use rekindle_types::channel::ChannelKind;
use rekindle_types::dto::community::MemberGroup;
use rekindle_types::subscription_events::ConversationRef;
use rekindle_workspace::target::{Channel, Community, TabKey, Target};

use self::conversation::Shown;
use self::list::{Item, List, Row};
use self::timeline::{say, Timeline};
use crate::store::Store;
use crate::text::Safe;

/// Where this client is in what a pane shows.
#[derive(Debug, Clone, Default)]
pub struct Pane {
    pub timeline: Timeline,
    pub list: List,
}

/// Whether a target can be shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Standing {
    Here,
    /// It has not loaded. Absence is never read as removal.
    Waiting(String),
    /// The Host said that it is over, and why.
    Gone(String),
}

#[must_use]
pub fn standing(target: &Target, store: &Store) -> Standing {
    match target {
        Target::Unreadable { .. } => {
            return Standing::Gone("What was in this pane could not be read back.".into());
        }
        Target::Group { group } => {
            return match &store.groups {
                None => Standing::Waiting("Waiting for your groups to load.".into()),
                Some(_) if store.group(group.as_str()).is_none() => {
                    Standing::Gone("You are no longer in this group.".into())
                }
                Some(_) => Standing::Here,
            };
        }
        Target::Direct { .. } | Target::Threads | Target::Activity => return Standing::Here,
        Target::Channel { .. }
        | Target::Thread { .. }
        | Target::Voice { .. }
        | Target::Members { .. } => {}
    }
    let TabKey::Community(key) = target.tab() else {
        return Standing::Here;
    };
    let Some(community) = store.community(key.as_str()) else {
        let text = "Waiting for this community to finish loading. Your place is kept.";
        return Standing::Waiting(text.into());
    };
    let (Target::Channel { channel, .. } | Target::Voice { channel, .. }) = target else {
        return Standing::Here;
    };
    if community.channel(channel.as_str()).is_some() {
        Standing::Here
    } else if community.view.catch_up.is_some() {
        Standing::Waiting("Waiting for this community to catch up.".into())
    } else {
        Standing::Gone("This channel was deleted.".into())
    }
}

/// Draw `target` in `area`. Returns where the cursor goes while writing.
pub fn draw(
    pane: &mut Pane,
    target: &Target,
    shown: Shown<'_>,
    area: Rect,
    buffer: &mut Buffer,
) -> Option<Position> {
    match standing(target, shown.store) {
        Standing::Here => {}
        Standing::Waiting(text) | Standing::Gone(text) => {
            say(&text, shown.theme, area, buffer);
            return None;
        }
    }
    if let Some(of) = conversation(target, shown.store) {
        return conversation::draw(&mut pane.timeline, target, &of, shown, area, buffer);
    }
    let rows = rows(target, shown.store);
    if rows.is_empty() {
        say(nothing(target), shown.theme, area, buffer);
        return None;
    }
    pane.list
        .draw(&rows, shown.focused, shown.theme, area, buffer);
    None
}

/// The conversation a pane shows. A forum channel has none of its own: it is
/// the list of its posts, each a thread.
#[must_use]
pub fn conversation(target: &Target, store: &Store) -> Option<ConversationRef> {
    target.conversation().filter(|of| !is_forum(of, store))
}

#[must_use]
pub fn is_forum(of: &ConversationRef, store: &Store) -> bool {
    matches!(of, ConversationRef::Channel { .. })
        && of
            .community()
            .and_then(|key| store.community(key)?.channel_of(of))
            .is_some_and(|channel| channel.channel_type.parse() == Ok(ChannelKind::Forum))
}

const fn nothing(target: &Target) -> &'static str {
    match target {
        Target::Channel { .. } => "Nothing was posted here yet.",
        Target::Threads => "You follow no threads. Reply in one, or press the follow key.",
        Target::Activity => "Nothing has happened yet.",
        _ => "There is nothing here.",
    }
}

/// The rows of a target that is a list; none for a conversation.
#[must_use]
pub fn rows(target: &Target, store: &Store) -> Vec<Row> {
    match target {
        Target::Members { community } => members(community, store),
        Target::Threads => threads(store),
        Target::Activity => store
            .activity
            .iter()
            .enumerate()
            .map(|(at, entry)| {
                let text = rekindle_client::infoview::activity_row(entry);
                Row::new(Item::Entry(at), text)
            })
            .collect(),
        Target::Channel { community, channel } => posts(community, channel, store),
        Target::Thread { .. }
        | Target::Voice { .. }
        | Target::Direct { .. }
        | Target::Group { .. }
        | Target::Unreadable { .. } => Vec::new(),
    }
}

/// The posts of a forum, the one answered last first.
fn posts(community: &Community, channel: &Channel, store: &Store) -> Vec<Row> {
    let Some(held) = store.community(community.as_str()) else {
        return Vec::new();
    };
    let mut posts: Vec<_> = held
        .threads
        .values()
        .filter(|thread| thread.channel_id == channel.as_str() && !thread.archived)
        .collect();
    posts.sort_by_key(|thread| std::cmp::Reverse(thread.last_message_at));
    posts
        .into_iter()
        .filter_map(|thread| {
            let of = ConversationRef::thread(community.as_str(), &thread.id);
            let by = store.author(&of, &thread.creator_pseudonym);
            let tag = thread.forum_tag.as_deref().unwrap_or_default();
            let last = format_time_short(thread.last_message_at);
            let detail = format!(
                "{}  {} replies, last {last}  {tag}",
                by.as_str(),
                thread.message_count
            );
            Some(Row {
                unread: store.unread(&of),
                detail: Some(Safe::line(&detail).as_str().to_owned()),
                ..Row::new(
                    Item::Open(Target::try_from(&of).ok()?),
                    Safe::line(&thread.name).as_str(),
                )
            })
        })
        .collect()
}

/// The members in the Host's order, each group under its name.
fn members(community: &Community, store: &Store) -> Vec<Row> {
    let Some(held) = store.community(community.as_str()) else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    let mut group = None;
    for member in &held.members {
        if group != Some(&member.group) {
            group = Some(&member.group);
            let name = match &member.group {
                MemberGroup::Role { name, .. } => Safe::line(name),
                MemberGroup::Online => Safe::line("Online"),
                MemberGroup::Offline => Safe::line("Offline"),
            };
            rows.push(Row {
                heading: true,
                ..Row::note(name.as_str())
            });
        }
        let item = Item::Member {
            community: community.as_str().to_owned(),
            pseudonym: member.pseudonym_key.clone(),
        };
        let name = Safe::line(&member.display_name);
        let status = member.custom_status.as_deref().map(Safe::line);
        rows.push(Row {
            dim: member.status == "offline",
            right: match member.status.as_str() {
                "away" | "busy" => member.status.clone(),
                _ => String::new(),
            },
            detail: status.map(|status| status.as_str().to_owned()),
            ..Row::new(item, name.as_str())
        });
    }
    rows
}

/// The threads we follow, the ones with something unread first, each part by
/// its last reply.
fn threads(store: &Store) -> Vec<Row> {
    let mut rows: Vec<Row> = store
        .followed
        .iter()
        .filter_map(|thread| {
            let of = ConversationRef::thread(&thread.community, &thread.thread_id);
            let target = Target::try_from(&of).ok()?;
            let name = Safe::line(thread.name.as_deref().unwrap_or("Thread"));
            let last = format_time_short(thread.place.time.wall_ms_i64().cast_unsigned());
            let community = store.community(&thread.community);
            let channel = community.and_then(|community| community.channel_of(&of));
            let place = Safe::line(&match (community, channel) {
                (Some(community), Some(channel)) => {
                    format!("{} #{}", community.view.name, channel.name)
                }
                (Some(community), None) => community.view.name.clone(),
                (None, _) => "not loaded".to_owned(),
            });
            Some(Row {
                unread: thread.unread,
                detail: Some(format!("{}  {last}", place.as_str())),
                ..Row::new(Item::Open(target), name.as_str())
            })
        })
        .collect();
    rows.sort_by_key(|row| row.unread == Unread::default());
    rows
}
