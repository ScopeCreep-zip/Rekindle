//! What goes around and under the text of a message.

use ratatui::style::Style;
use ratatui::text::{Line, Span};
use rekindle_client::fmt::{delivery_retry_text, format_bytes, format_time_short};
use rekindle_types::dto::channel_message::MessageAttachment;
use rekindle_types::history_place::HistoryPlace;
use rekindle_types::message::SendState;
use rekindle_types::subscription_events::ConversationRef;
use rekindle_types::thread::ThreadInfo;

use crate::content::picture::kind_of_type;
use crate::pane::list::{fit, width};
use crate::store::conversation::Conversation;
use crate::store::message::Message;
use crate::store::pictures::{Standing, Want};
use crate::store::Store;
use crate::tokens::{Glyph, Theme, Token};
use crate::words::message as words;

/// The most columns a picture takes: the measure of a line of text.
const MOST_COLUMNS: usize = 88;

/// What drawing a message needs beside the message.
pub(super) struct Draw<'a> {
    pub(super) of: &'a ConversationRef,
    pub(super) store: &'a Store,
    pub(super) theme: &'a Theme,
    pub(super) conversation: &'a Conversation,
    pub(super) width: usize,
    pub(super) unread_from: Option<&'a HistoryPlace>,
    pub(super) threads: Vec<&'a ThreadInfo>,
}

impl Draw<'_> {
    /// `text` in the middle of a line across the pane.
    pub(super) fn rule(&self, text: &str, style: Style) -> Line<'static> {
        let text = fit(text, self.width.saturating_sub(6), self.theme);
        let left = self.width.saturating_sub(width(&text) + 2);
        let (before, after) = (left / 2, left - left / 2);
        let line = self.theme.glyph(Glyph::Rule);
        let (before, after) = (line.repeat(before), line.repeat(after));
        Line::styled(format!("{before} {text} {after}"), style)
    }

    pub(super) fn note(&self, text: &str, style: Style) -> Line<'static> {
        let text = fit(text, self.width.saturating_sub(2), self.theme);
        Line::styled(format!("  {text}"), style)
    }

    /// The message answered, on one line.
    pub(super) fn quote(&self, parent: &str) -> Line<'static> {
        let text = self.conversation.find(parent).map_or_else(
            || words::UNLOADED_MESSAGE.to_owned(),
            |row| {
                let who = self.store.author(self.of, &row.author);
                let nothing = self.theme.glyph(Glyph::Cut);
                let said = row.text().map_or(nothing, crate::text::Safe::as_str);
                format!("{}: {}", who.as_str(), said.replace('\n', " "))
            },
        );
        // Whom and what it answers, behind one bar.
        let bar = self.theme.glyph(Glyph::Quote);
        self.note(&format!("{bar} {text}"), self.theme.text(Token::Muted))
    }

    /// The file, poll, reactions and thread under a message.
    pub(super) fn attached(&self, row: &Message, lines: &mut Vec<Line<'static>>) {
        let muted = self.theme.text(Token::Muted);
        if let Some(file) = &row.file {
            let name = crate::text::Safe::line(&file.filename);
            let saved = if file.downloaded { words::SAVED } else { "" };
            let size = format_bytes(file.total_size);
            let text = format!("{} {} ({size}{saved})", words::A_FILE, name.as_str());
            lines.push(self.note(&text, self.theme.text(Token::Body)));
            self.picture(file, lines);
        }
        if let Some(poll) = &row.poll {
            let question = crate::text::Safe::line(&poll.question);
            let ended = if poll.closed { words::CLOSED } else { "" };
            let text = format!("{} {}{ended}", words::POLL, question.as_str());
            lines.push(self.note(&text, muted));
            for answer in &poll.answers {
                let ours = poll.selected_answers.contains(&answer.index);
                let mark = self.theme.glyph(if ours {
                    Glyph::Checked
                } else {
                    Glyph::Unchecked
                });
                let text = crate::text::Safe::line(&answer.text);
                let line = format!("{mark} {}  {}", text.as_str(), answer.vote_count);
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
            lines.push(self.note(&all.join("   "), muted));
        }
        let about = |thread: &&&ThreadInfo| {
            row.id.as_ref() == Some(&thread.starter.message_id)
                && thread.starter.author == row.author
        };
        if let Some(thread) = self.threads.iter().find(about) {
            let replies = match thread.message_count {
                0 => words::THREAD.to_owned(),
                1 => words::ONE_REPLY.to_owned(),
                count => format!("{count} {}", words::REPLIES),
            };
            let last = format_time_short(thread.last_message_at);
            let opens = self.theme.glyph(Glyph::Folded);
            let text = format!("{opens} {replies}, {} {last}", words::LAST);
            lines.push(self.note(&text, self.theme.text(Token::Accent)));
        }
    }

    /// The picture a file is, under its name: a file of a channel that is
    /// on this device, of a kind that is decoded, on a terminal that can
    /// show one. Until it is decoded only its name stands there.
    fn picture(&self, file: &MessageAttachment, lines: &mut Vec<Line<'static>>) {
        let (Some(kind), ConversationRef::Channel { community, channel }) =
            (kind_of_type(&file.mime_type), self.of)
        else {
            return;
        };
        if !file.downloaded || !self.theme.shows_pictures() {
            return;
        }
        let room = self.width.saturating_sub(2).min(MOST_COLUMNS);
        let want = Want {
            community: community.clone(),
            channel: channel.clone(),
            attachment: file.attachment_id.clone(),
            kind,
            room: u16::try_from(room).unwrap_or(u16::MAX),
        };
        match self.store.pictures.of(want) {
            Standing::Awaited => {}
            Standing::Refused(why) => {
                let text = format!("{}: {why}", words::NO_PICTURE);
                lines.push(self.note(&text, self.theme.text(Token::Muted)));
            }
            Standing::Shown(picture) => {
                let half = self.theme.glyph(Glyph::UpperHalf);
                let (_, rows) = picture.cells();
                for row in 0..rows {
                    let mut spans = vec![Span::raw("  ")];
                    spans.extend(
                        picture.row(row).map(|(upper, lower)| {
                            Span::styled(half, self.theme.pixels(upper, lower))
                        }),
                    );
                    lines.push(Line::from(spans));
                }
            }
        }
    }

    /// How far our own message got.
    pub(super) fn delivery(&self, row: &Message, lines: &mut Vec<Line<'static>>) {
        if !row.own {
            return;
        }
        let muted = self.theme.text(Token::Muted);
        if let Some(retry) = &row.retry {
            lines.push(self.note(&delivery_retry_text(retry), self.theme.text(Token::Warning)));
            return;
        }
        match row.state {
            SendState::AwaitingKey => lines.push(self.note(words::AWAITING_KEY, muted)),
            SendState::Queued => lines.push(self.note(words::SENDING, muted)),
            SendState::Failed => {
                let why = row
                    .failure
                    .as_ref()
                    .map_or(words::NOT_SENT, crate::text::Safe::as_str);
                let text = format!("{}: {why}", words::SEND_FAILED);
                lines.push(self.note(&text, self.theme.text(Token::Error)));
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
    store.community(community).map_or_default(|held| {
        held.threads
            .values()
            .filter(|thread| thread.channel_id == *channel)
            .collect()
    })
}
