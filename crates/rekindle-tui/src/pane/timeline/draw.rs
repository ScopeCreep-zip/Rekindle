//! What goes around and under the text of a message.

use ratatui::style::Style;
use ratatui::text::Line;
use rekindle_client::fmt::{delivery_retry_text, format_bytes, format_time_short};
use rekindle_types::history_place::HistoryPlace;
use rekindle_types::message::SendState;
use rekindle_types::subscription_events::ConversationRef;
use rekindle_types::thread::ThreadInfo;

use crate::store::conversation::Conversation;
use crate::store::message::Message;
use crate::store::Store;
use crate::text::fit;
use crate::theme::ThemeManager;

/// What drawing a message needs beside the message.
pub(super) struct Draw<'a> {
    pub(super) of: &'a ConversationRef,
    pub(super) store: &'a Store,
    pub(super) theme: &'a ThemeManager,
    pub(super) conversation: &'a Conversation,
    pub(super) width: usize,
    pub(super) unread_from: Option<&'a HistoryPlace>,
    pub(super) threads: Vec<&'a ThreadInfo>,
}

impl Draw<'_> {
    /// `text` in the middle of a line across the pane.
    pub(super) fn rule(&self, text: &str, style: Style) -> Line<'static> {
        let text = fit(text, self.width.saturating_sub(6));
        let left = self.width.saturating_sub(crate::text::width(&text) + 2);
        let (before, after) = (left / 2, left - left / 2);
        let line = self.theme.lines().horizontal_top;
        let (before, after) = (line.repeat(before), line.repeat(after));
        Line::styled(format!("{before} {text} {after}"), style)
    }

    pub(super) fn note(&self, text: &str, style: Style) -> Line<'static> {
        let text = fit(text, self.width.saturating_sub(2));
        Line::styled(format!("  {text}"), style)
    }

    /// The message answered, on one line.
    pub(super) fn quote(&self, parent: &str) -> Line<'static> {
        let text = self.conversation.find(parent).map_or_else(
            || "a message that is not loaded".to_owned(),
            |row| {
                let who = self.store.author(self.of, &row.author);
                let said = row.text().map_or("…", crate::text::Safe::as_str);
                format!("{}: {}", who.as_str(), said.replace('\n', " "))
            },
        );
        let corner = self.theme.lines().top_left;
        self.note(&format!("{corner} {text}"), self.theme.style("dimmed"))
    }

    /// The file, poll, reactions and thread under a message.
    pub(super) fn attached(&self, row: &Message, lines: &mut Vec<Line<'static>>) {
        let muted = self.theme.style("muted");
        if let Some(file) = &row.file {
            let name = crate::text::Safe::line(&file.filename);
            let saved = if file.downloaded { ", saved" } else { "" };
            let size = format_bytes(file.total_size);
            let text = format!("[file] {} ({size}{saved})", name.as_str());
            lines.push(self.note(&text, self.theme.style("info_style")));
        }
        if let Some(poll) = &row.poll {
            let question = crate::text::Safe::line(&poll.question);
            let ended = if poll.closed { " (closed)" } else { "" };
            lines.push(self.note(&format!("[poll] {}{ended}", question.as_str()), muted));
            for answer in &poll.answers {
                let ours = poll.selected_answers.contains(&answer.index);
                let mark = if ours { "x" } else { " " };
                let text = crate::text::Safe::line(&answer.text);
                let line = format!("[{mark}] {}  {}", text.as_str(), answer.vote_count);
                lines.push(self.note(&line, muted));
            }
        }
        if !row.reactions.is_empty() {
            let all: Vec<String> = row
                .reactions
                .iter()
                .map(|group| {
                    let emoji = crate::text::Safe::line(&group.emoji);
                    format!("{} {}", emoji.as_str(), group.count)
                })
                .collect();
            lines.push(self.note(&all.join("   "), self.theme.style("dimmed")));
        }
        let about = |thread: &&&ThreadInfo| {
            row.id.as_ref() == Some(&thread.starter.message_id)
                && thread.starter.author == row.author
        };
        if let Some(thread) = self.threads.iter().find(about) {
            let replies = match thread.message_count {
                0 => "thread".to_owned(),
                1 => "1 reply".to_owned(),
                count => format!("{count} replies"),
            };
            let last = format_time_short(thread.last_message_at);
            let text = format!("> {replies}, last {last}");
            lines.push(self.note(&text, self.theme.style("keyword")));
        }
    }

    /// How far our own message got.
    pub(super) fn delivery(&self, row: &Message, lines: &mut Vec<Line<'static>>) {
        if !row.own {
            return;
        }
        let muted = self.theme.style("muted");
        if let Some(retry) = &row.retry {
            lines.push(self.note(
                &delivery_retry_text(retry),
                self.theme.style("warning_style"),
            ));
            return;
        }
        match row.state {
            SendState::AwaitingKey => lines.push(self.note("waiting for a key", muted)),
            SendState::Queued => lines.push(self.note("sending", muted)),
            SendState::Failed => {
                let why = row
                    .failure
                    .as_ref()
                    .map_or("not sent", crate::text::Safe::as_str);
                let text = format!("Failed: {why}");
                lines.push(self.note(&text, self.theme.style("error_style")));
            }
            // Only a direct message has a reader who tells us, and only the
            // newest one says it.
            SendState::Delivered | SendState::Read | SendState::Sent => {
                let newest = self
                    .conversation
                    .rows()
                    .rev()
                    .find(|held| held.own)
                    .is_some_and(|held| held.place == row.place);
                if newest && matches!(self.of, ConversationRef::Dm { .. }) {
                    lines.push(self.note(row.state.as_str(), muted));
                }
            }
        }
    }
}

/// The threads about messages of `of`, when it is a channel.
pub(super) fn threads_by_message<'a>(
    of: &ConversationRef,
    store: &'a Store,
) -> Vec<&'a ThreadInfo> {
    let ConversationRef::Channel { community, channel } = of else {
        return Vec::new();
    };
    store
        .community(community)
        .map(|held| {
            held.threads
                .values()
                .filter(|thread| thread.channel_id == *channel)
                .collect()
        })
        .unwrap_or_default()
}
