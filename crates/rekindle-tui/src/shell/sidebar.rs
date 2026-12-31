//! The sidebar: the channels of a community, or the people and groups of the
//! DMs tab. It is a [`List`](crate::pane::list::List) like every other; only
//! its rows are made here.

use std::collections::HashSet;

use rekindle_types::attention::Unread;
use rekindle_types::channel::ChannelKind;
use rekindle_types::dto::community::CommunityChannelView;
use rekindle_types::friend::FriendshipState;
use rekindle_types::subscription_events::{ConversationRef, VoiceScope};
use rekindle_workspace::target::{TabKey, Target};

use crate::pane::list::{Item, Row};
use crate::store::{Community, Store};
use crate::text::Safe;
use crate::tokens::Glyph;
use crate::words::sidebar as words;
use crate::words::standing;

/// The rows of `tab`, without what is under a heading in `folded`.
#[must_use]
pub fn rows(tab: &TabKey, folded: &HashSet<String>, store: &Store) -> Vec<Row> {
    let mut rows = match tab {
        TabKey::Home => people(folded, store),
        TabKey::Community(key) => store
            .community(key.as_str())
            .map_or_default(|community| channels(community, folded, store)),
    };
    rows.push(Row::note(""));
    let waiting = store.followed.iter().map(|thread| thread.unread).sum();
    rows.push(Row {
        unread: waiting,
        ..Row::new(Item::Open(Target::Threads), standing::THREADS)
    });
    rows.push(Row::new(Item::Open(Target::Activity), standing::ACTIVITY));
    rows
}

/// `rows` under a heading that hides them, except the ones that wait for the
/// user: nothing unread is ever out of sight.
fn section(name: &str, key: &str, rows: Vec<Row>, folded: &HashSet<String>, all: &mut Vec<Row>) {
    if rows.is_empty() {
        return;
    }
    let shut = folded.contains(key);
    all.push(Row {
        heading: true,
        mark: Some(if shut { Glyph::Folded } else { Glyph::Open }),
        ..Row::new(Item::Fold(key.to_owned()), name)
    });
    all.extend(
        rows.into_iter()
            .filter(|row| !shut || row.unread != Unread::default())
            .map(|row| Row {
                indent: row.indent + 1,
                ..row
            }),
    );
}

fn channels(community: &Community, folded: &HashSet<String>, store: &Store) -> Vec<Row> {
    let view = &community.view;
    let in_category = |id: Option<&str>| -> Vec<Row> {
        view.channels
            .iter()
            .filter(|channel| channel.category_id.as_deref() == id)
            .flat_map(|channel| channel_rows(&view.id, channel, store))
            .collect()
    };
    let mut rows = in_category(None);
    let mut categories: Vec<_> = view.categories.iter().collect();
    categories.sort_by_key(|category| category.sort_order);
    for category in categories {
        let name = Safe::line(&category.name);
        let under = in_category(Some(&category.id));
        section(name.as_str(), &category.id, under, folded, &mut rows);
    }
    rows
}

/// What opening `channel` shows.
#[must_use]
pub fn channel_target(community: &str, channel: &CommunityChannelView) -> Option<Target> {
    let of = ConversationRef::channel(community, &channel.id);
    match Target::try_from(&of).ok()? {
        Target::Channel {
            community,
            channel: id,
        } if channel.channel_type.parse().is_ok_and(ChannelKind::is_room) => Some(Target::Voice {
            community,
            channel: id,
        }),
        target => Some(target),
    }
}

/// A channel, and under a voice room who is in it.
fn channel_rows(community: &str, channel: &CommunityChannelView, store: &Store) -> Vec<Row> {
    let Some(target) = channel_target(community, channel) else {
        return Vec::new();
    };
    let is_room = matches!(target, Target::Voice { .. });
    let sign = if is_room { '~' } else { '#' };
    let name = Safe::line(&channel.name);
    let mut rows = vec![Row {
        dim: channel.locked,
        right: if channel.locked {
            words::LOCKED_ROW.to_owned()
        } else {
            String::new()
        },
        unread: store.unread(&ConversationRef::channel(community, &channel.id)),
        ..Row::new(Item::Open(target), format!("{sign} {}", name.as_str()))
    }];
    let scope = VoiceScope::Community {
        community: community.to_owned(),
        channel: channel.id.clone(),
    };
    if let Some(room) = store.room(&scope).filter(|_| is_room) {
        rows[0].right = match room.participants.len() {
            0 => String::new(),
            count => count.to_string(),
        };
        rows.extend(room.participants.iter().map(|person| {
            let item = Item::Member {
                community: community.to_owned(),
                pseudonym: person.pseudonym_key.clone(),
            };
            let name = Safe::line(&person.display_name);
            Row {
                indent: 1,
                mark: Some(room.mark(&person.pseudonym_key)),
                dim: !room.speaking.contains(&person.pseudonym_key),
                ..Row::new(item, name.as_str())
            }
        }));
    }
    rows
}

fn people(folded: &HashSet<String>, store: &Store) -> Vec<Row> {
    let mut all = Vec::new();
    let mut friends: Vec<_> = store
        .friends
        .iter()
        .flatten()
        .filter(|friend| friend.friendship_state == FriendshipState::Accepted)
        .collect();
    friends.sort_by_key(|friend| (presence(friend.status.as_wire_str()).0, friend.shown_name()));
    let direct = friends
        .into_iter()
        .filter_map(|friend| {
            let of = ConversationRef::dm(&friend.public_key);
            let status = friend.status.as_wire_str();
            let (rank, mark) = presence(status);
            let name = Safe::line(friend.shown_name());
            Some(Row {
                dim: rank == RANK_OFFLINE,
                mark: Some(mark),
                // Here or not is the mark; away and busy are said in words.
                right: match rank {
                    RANK_AWAY | RANK_BUSY => status.to_owned(),
                    _ => String::new(),
                },
                unread: store.unread(&of),
                ..Row::new(Item::Open(Target::try_from(&of).ok()?), name.as_str())
            })
        })
        .collect();
    section(words::DIRECT, "direct", direct, folded, &mut all);
    let (invites, groups): (Vec<_>, Vec<_>) = store
        .groups
        .iter()
        .flatten()
        .partition(|group| group.pending);
    let groups = groups
        .into_iter()
        .filter_map(|group| {
            let of = ConversationRef::group(&group.group_id);
            let name = Safe::line(&group.name);
            Some(Row {
                unread: store.unread(&of),
                ..Row::new(Item::Open(Target::try_from(&of).ok()?), name.as_str())
            })
        })
        .collect();
    section(words::GROUPS, "groups", groups, folded, &mut all);
    let requests = store.requests.iter().map(|request| {
        let name = Safe::line(&request.display_name);
        Row::new(Item::Request(request.public_key.clone()), name.as_str())
    });
    let invites = invites.into_iter().map(|group| {
        let name = Safe::line(&group.name);
        Row {
            right: words::GROUP_INVITE.to_owned(),
            ..Row::new(Item::Invite(group.group_id.clone()), name.as_str())
        }
    });
    let requests = requests.chain(invites).collect();
    section(words::REQUESTS, "requests", requests, folded, &mut all);
    all
}

const RANK_AWAY: u8 = 1;
const RANK_BUSY: u8 = 2;
const RANK_OFFLINE: u8 = 3;

/// Where a status is listed, the most here first, and its mark: filled for
/// whoever is here. The mark is never the only sign: away and busy are said
/// in words, and whoever is not here is dimmed too.
#[must_use]
pub fn presence(status: &str) -> (u8, Glyph) {
    match status {
        "online" => (0, Glyph::Selected),
        "away" => (RANK_AWAY, Glyph::Unselected),
        "busy" => (RANK_BUSY, Glyph::Unselected),
        _ => (RANK_OFFLINE, Glyph::Unselected),
    }
}
