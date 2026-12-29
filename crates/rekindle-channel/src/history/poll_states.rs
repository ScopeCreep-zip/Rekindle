//! A channel's polls (plan E3.3): each poll's create, close and votes are
//! ops on their authors' channel outboxes, aggregated by every reader. A
//! poll's id is derived from its creator's pseudonym and the create's nonce
//! ([`crate::poll_id_of`]), so only the creator's creates name it (rule E1:
//! no commit time, which the author signs and could backdate, decides
//! ownership); its latest create by stream place before the close is kept, and
//! only the creator's close closes it. A poll shows on its message only when
//! the message is the creator's. Before the close each voter counts once, its latest vote by
//! stream place. The close names the vote it counted for each voter (voter,
//! stream place), and from then on readers count exactly those votes: no
//! cross-author clock exists (rule E1), so a vote's place against the close
//! is the closer's view of the voter's stream, as a departure head names a
//! departed author's chain position, never the voter's own signed commit
//! time, which the voter could backdate.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use rekindle_codec::community::channel_record::ChannelRecordEntry;
use rekindle_types::dto::channel_message::{MessagePoll, MessagePollAnswer};
use rekindle_types::epoch::StreamPlace;

use crate::deps::OutboxItem;

/// One poll as its entries leave it.
#[derive(Debug, Clone)]
pub struct PollTally {
    /// The author's pseudonym hex.
    pub author: String,
    pub message_id: String,
    pub question: String,
    pub answers: Vec<String>,
    pub multi_select: bool,
    pub expires_at: Option<u64>,
    pub closed: bool,
    /// Each voter's counted answers.
    pub votes: BTreeMap<String, Vec<u8>>,
    /// Each counted voter's stream place of the vote counted.
    pub vote_places: BTreeMap<String, StreamPlace>,
    /// The creator's stream place of the create kept.
    order: StreamPlace,
}

/// Every poll among `entries`, by poll id.
#[must_use]
pub fn poll_tallies(entries: &[OutboxItem]) -> BTreeMap<[u8; 16], PollTally> {
    let mut polls: BTreeMap<[u8; 16], PollTally> = BTreeMap::new();
    let mut creates: Vec<&OutboxItem> = (entries.iter())
        .filter(|i| matches!(i.entry, ChannelRecordEntry::PollCreate(_)))
        .collect();
    creates.sort_by_key(|i| (i.author.0, i.stream_place));
    for item in creates {
        let ChannelRecordEntry::PollCreate(create) = &item.entry else {
            continue;
        };
        let poll_id = crate::polls::poll_id_of(&item.author, &create.nonce);
        // The id binds the creator, so only its own later create replaces.
        if polls
            .get(&poll_id)
            .is_none_or(|p| item.stream_place > p.order)
        {
            polls.insert(
                poll_id,
                PollTally {
                    author: hex::encode(item.author.0),
                    message_id: create.message_id.clone(),
                    question: create.question.clone(),
                    answers: create.answers.clone(),
                    multi_select: create.multi_select,
                    expires_at: create.expires_at,
                    closed: false,
                    votes: BTreeMap::new(),
                    vote_places: BTreeMap::new(),
                    order: item.stream_place,
                },
            );
        }
    }
    let closes = complete_closes(entries, &polls);
    let mut latest: HashMap<([u8; 16], String), (StreamPlace, Vec<u8>)> = HashMap::new();
    for item in entries {
        let ChannelRecordEntry::PollVote(vote) = &item.entry else {
            continue;
        };
        let Some(poll) = polls.get(&vote.poll_id) else {
            continue;
        };
        let voter = hex::encode(item.author.0);
        // Once closed, only the vote the close names for this voter counts.
        if let Some((_, counted)) = closes.get(&vote.poll_id) {
            if counted.get(&voter) != Some(&item.stream_place) {
                continue;
            }
        }
        let key = (vote.poll_id, voter);
        if latest
            .get(&key)
            .is_none_or(|(place, _)| item.stream_place > *place)
        {
            let answers = sanitize(
                vote.selected_answers.clone(),
                poll.answers.len(),
                poll.multi_select,
            );
            latest.insert(key, (item.stream_place, answers));
        }
    }
    for poll_id in closes.keys() {
        if let Some(poll) = polls.get_mut(poll_id) {
            poll.closed = true;
        }
    }
    for ((poll_id, voter), (place, answers)) in latest {
        if let Some(poll) = polls.get_mut(&poll_id) {
            poll.vote_places.insert(voter.clone(), place);
            poll.votes.insert(voter, answers);
        }
    }
    polls
}

/// A message's poll, keyed by (message id, the creator's pseudonym hex): a
/// poll shows only on its creator's own message.
pub type PollsByMessage = HashMap<(String, String), MessagePoll>;

/// A close's parts as read so far.
struct CloseParts {
    parts: u16,
    /// The stream place of its earliest part.
    first: StreamPlace,
    counted: BTreeMap<u16, Vec<(String, StreamPlace)>>,
}

/// A complete close: the stream place of its earliest part, and the place of
/// the vote it counts for each voter.
type Close = (StreamPlace, HashMap<String, StreamPlace>);

/// Each poll's close among `entries`: the creator's earliest close (by its
/// first part's stream place) whose every part is read. A part naming another
/// part count than its close's first is ignored.
fn complete_closes(
    entries: &[OutboxItem],
    polls: &BTreeMap<[u8; 16], PollTally>,
) -> HashMap<[u8; 16], Close> {
    let mut read: BTreeMap<([u8; 16], [u8; 16]), CloseParts> = BTreeMap::new();
    for item in entries {
        let ChannelRecordEntry::PollClose(close) = &item.entry else {
            continue;
        };
        let by_creator = (polls.get(&close.poll_id))
            .is_some_and(|poll| poll.author == hex::encode(item.author.0));
        if !by_creator || close.part >= close.parts {
            continue;
        }
        let parts = read
            .entry((close.poll_id, close.close_id))
            .or_insert_with(|| CloseParts {
                parts: close.parts,
                first: item.stream_place,
                counted: BTreeMap::new(),
            });
        if parts.parts != close.parts {
            continue;
        }
        parts.first = parts.first.min(item.stream_place);
        let counted = (close.counted.iter()).map(|c| (c.voter.clone(), c.stream_place));
        parts
            .counted
            .entry(close.part)
            .or_insert_with(|| counted.collect());
    }
    let mut closes: HashMap<[u8; 16], Close> = HashMap::new();
    for ((poll_id, _), close) in read {
        let complete = close.counted.len() == usize::from(close.parts);
        if !complete
            || closes
                .get(&poll_id)
                .is_some_and(|(first, _)| *first <= close.first)
        {
            continue;
        }
        let counted = close.counted.into_values().flatten().collect();
        closes.insert(poll_id, (close.first, counted));
    }
    closes
}

/// Each poll among `entries` as the message it is attached to shows it
/// (`my_pseudonym`'s own answers selected), keyed by (message id, creator);
/// a creator's two polls on one message show the later by its stream place.
#[must_use]
pub fn build_poll_states(entries: &[OutboxItem], my_pseudonym: &str) -> PollsByMessage {
    let mut by_message: BTreeMap<(String, String), (StreamPlace, MessagePoll)> = BTreeMap::new();
    for (poll_id, poll) in poll_tallies(entries) {
        let mut voters: Vec<BTreeSet<String>> = vec![BTreeSet::new(); poll.answers.len()];
        for (voter, answers) in &poll.votes {
            for answer in answers {
                if let Some(set) = voters.get_mut(usize::from(*answer)) {
                    set.insert(voter.clone());
                }
            }
        }
        let answers = (poll.answers.iter().enumerate())
            .map(|(idx, text)| {
                let voters: Vec<String> = voters
                    .get(idx)
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .collect();
                MessagePollAnswer {
                    index: u8::try_from(idx).unwrap_or(u8::MAX),
                    text: text.clone(),
                    vote_count: u32::try_from(voters.len()).unwrap_or(u32::MAX),
                    voters,
                }
            })
            .collect();
        let shown = MessagePoll {
            poll_id: hex::encode(poll_id),
            question: poll.question,
            answers,
            multi_select: poll.multi_select,
            expires_at: poll.expires_at,
            closed: poll.closed,
            selected_answers: poll.votes.get(my_pseudonym).cloned().unwrap_or_default(),
        };
        let key = (poll.message_id, poll.author);
        if by_message
            .get(&key)
            .is_none_or(|(order, _)| poll.order >= *order)
        {
            by_message.insert(key, (poll.order, shown));
        }
    }
    by_message
        .into_iter()
        .map(|(id, (_, poll))| (id, poll))
        .collect()
}

fn sanitize(selected: Vec<u8>, answer_count: usize, multi_select: bool) -> Vec<u8> {
    let mut answers: Vec<u8> = (selected.into_iter())
        .filter(|answer| usize::from(*answer) < answer_count)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    answers.sort_unstable();
    if !multi_select {
        answers.truncate(1);
    }
    answers
}

#[cfg(test)]
#[path = "poll_states_tests.rs"]
mod tests;
