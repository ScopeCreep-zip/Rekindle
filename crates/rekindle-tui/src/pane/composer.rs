//! The composers, one for each conversation. Every pane that shows a
//! conversation writes in the same one, because its draft is one.

use std::collections::HashMap;

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::Widget;
use rekindle_client::ClientError;
use rekindle_ipc::protocol::{
    dm, group_dm, ChannelMessageRequest, CommunityRequest, DraftRequest, IpcRequest, RichRequest,
};
use rekindle_types::draft::{Draft, STALE};
use rekindle_types::key_format::MAX_MESSAGE_LEN;
use rekindle_types::subscription_events::ConversationRef;
use rekindle_workspace::draft::{Composer, ComposerEffect, ComposerEvent};

use super::editor::{caret, on_screen, Editor, Field};
use super::list::{fit, wrap};
use crate::content::marks;
use crate::input::action::Action;
use crate::tokens::{Glyph, Theme, Token};
use crate::words::composer as words;

/// How many lines of text a composer shows before it scrolls.
const LINES: usize = 8;

/// What a request was for, so that its answer finds its way back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    Save,
    Send,
    Read,
    Edit,
}

/// A request a composer has for the Host.
#[derive(Debug)]
pub struct Ask {
    pub of: ConversationRef,
    pub asked: Asked,
    pub request: IpcRequest,
}

/// What a composer wants done.
#[derive(Debug)]
pub enum Wanted {
    Ask(Box<Ask>),
    /// Tell the user.
    Explain(String),
}

/// A message being changed. The draft beside it is left alone.
struct Edit {
    message: String,
    field: Field,
}

#[derive(Default)]
struct Open {
    composer: Composer,
    editor: Editor,
    edit: Option<Edit>,
    also_to_channel: bool,
    /// An answer was lost with the link.
    unanswered: bool,
    /// What was sent from here by this client, oldest first.
    sent: Vec<String>,
    /// The text handed to the Host and not yet answered for.
    sending: Option<String>,
    /// While recalling: how far back, and what was being written before.
    recalling: Option<(usize, String)>,
}

/// How many sent texts a composer keeps to recall. The oldest goes first.
const RECALLED: usize = 50;

impl Open {
    fn shown(&self) -> &Draft {
        self.edit
            .as_ref()
            .map_or_else(|| self.composer.text(), |edit| &edit.field.text)
    }
}

#[derive(Default)]
pub struct Composers {
    open: HashMap<ConversationRef, Open>,
}

impl Composers {
    /// What is typed in `of`, empty before it is opened.
    #[must_use]
    pub fn text(&self, of: &ConversationRef) -> Option<&Draft> {
        self.open.get(of).map(Open::shown)
    }

    #[must_use]
    pub fn is_empty(&self, of: &ConversationRef) -> bool {
        self.text(of).is_none_or(|draft| draft.text.is_empty())
    }

    /// Whether the composer answers or changes a message.
    #[must_use]
    pub fn is_replying(&self, of: &ConversationRef) -> bool {
        self.open
            .get(of)
            .is_some_and(|open| open.edit.is_some() || open.composer.text().reply_to.is_some())
    }

    /// Read the draft of a conversation that came on screen.
    pub fn show(&mut self, of: &ConversationRef) -> Vec<Wanted> {
        if self.open.contains_key(of) {
            return Vec::new();
        }
        self.step(of, ComposerEvent::Changed(u64::MAX))
    }

    /// The Host answers again. Whatever was asked is settled by its draft.
    pub fn attached(&mut self) -> Vec<Wanted> {
        let of: Vec<_> = self.open.keys().cloned().collect();
        of.iter()
            .flat_map(|of| {
                let lost = self
                    .open
                    .get_mut(of)
                    .is_some_and(|open| std::mem::take(&mut open.unanswered));
                let event = if lost {
                    ComposerEvent::Unanswered
                } else {
                    ComposerEvent::Changed(u64::MAX)
                };
                self.step(of, event)
            })
            .collect()
    }

    /// `WorkspaceEvent::DraftChanged`.
    pub fn changed(&mut self, of: &ConversationRef, revision: u64) -> Vec<Wanted> {
        if !self.open.contains_key(of) {
            return Vec::new();
        }
        self.step(of, ComposerEvent::Changed(revision))
    }

    /// Type `text`.
    pub fn insert(&mut self, of: &ConversationRef, text: &str) -> Vec<Wanted> {
        self.write(of, |editor, draft| Some(editor.insert(text, draft)))
            .unwrap_or_default()
    }

    /// Run `action` in a composer `cells` wide. `None` when it edits nothing.
    pub fn edit(
        &mut self,
        of: &ConversationRef,
        action: Action,
        cells: usize,
    ) -> Option<Vec<Wanted>> {
        self.write(of, |editor, draft| editor.apply(action, draft, cells))
    }

    fn write(
        &mut self,
        of: &ConversationRef,
        change: impl FnOnce(&mut Editor, &Draft) -> Option<Draft>,
    ) -> Option<Vec<Wanted>> {
        let open = self.open.entry(of.clone()).or_default();
        if let Some(edit) = &mut open.edit {
            return edit.field.write(change).map(|()| Vec::new());
        }
        let draft = change(&mut open.editor, open.composer.text())?;
        // A recalled text that is edited is the text being written.
        open.recalling = None;
        Some(self.step(of, ComposerEvent::Edited(draft)))
    }

    /// Put an earlier sent text in the composer, or with `back` false a
    /// later one. What was being written is kept and comes back after the
    /// latest. At either end the composer is left as it is.
    pub fn recall(&mut self, of: &ConversationRef, back: bool) -> Vec<Wanted> {
        let open = self.open.entry(of.clone()).or_default();
        if open.edit.is_some() {
            return Vec::new();
        }
        if open.sent.is_empty() {
            return vec![Wanted::Explain(words::NOTHING_SENT.to_owned())];
        }
        let newest = open.sent.len() - 1;
        let text = match (open.recalling.take(), back) {
            (None, true) => {
                let written = open.composer.text().text.clone();
                open.recalling = Some((0, written));
                open.sent.get(newest).cloned()
            }
            (None, false) => None,
            (Some((at, written)), true) => {
                let at = (at + 1).min(newest);
                open.recalling = Some((at, written));
                open.sent.get(newest - at).cloned()
            }
            (Some((0, written)), false) => Some(written),
            (Some((at, written)), false) => {
                open.recalling = Some((at - 1, written));
                open.sent.get(newest - (at - 1)).cloned()
            }
        };
        let Some(text) = text else {
            return Vec::new();
        };
        let draft = Draft {
            caret: u32::try_from(text.chars().count()).unwrap_or(u32::MAX),
            text,
            reply_to: open.composer.text().reply_to.clone(),
        };
        self.step(of, ComposerEvent::Edited(draft))
    }

    /// Answer the message `id`, or no message.
    pub fn reply(&mut self, of: &ConversationRef, id: Option<String>) -> Vec<Wanted> {
        let open = self.open.entry(of.clone()).or_default();
        open.edit = None;
        let draft = Draft {
            reply_to: id,
            ..open.composer.text().clone()
        };
        self.step(of, ComposerEvent::Edited(draft))
    }

    /// Change our message `id`, which says `text`.
    pub fn change(&mut self, of: &ConversationRef, id: String, text: &str) {
        self.open.entry(of.clone()).or_default().edit = Some(Edit {
            message: id,
            field: Field::holding(text),
        });
    }

    /// Stop answering or changing a message. What was typed stays.
    pub fn cancel(&mut self, of: &ConversationRef) -> Vec<Wanted> {
        let edited = self
            .open
            .get_mut(of)
            .and_then(|open| open.edit.take())
            .is_some();
        if edited {
            return Vec::new();
        }
        self.reply(of, None)
    }

    /// Throw away what is typed in `of`. A reply stays a reply, and a
    /// message being changed is no longer being changed. The Host holds
    /// the draft, so it is told like any other edit.
    pub fn empty(&mut self, of: &ConversationRef) -> Vec<Wanted> {
        let open = self.open.entry(of.clone()).or_default();
        if open.edit.take().is_some() {
            return Vec::new();
        }
        let draft = Draft {
            text: String::new(),
            caret: 0,
            reply_to: open.composer.text().reply_to.clone(),
        };
        self.step(of, ComposerEvent::Edited(draft))
    }

    /// Whether the next reply is shown in the thread's channel too.
    #[must_use]
    pub fn goes_to_channel(&self, of: &ConversationRef) -> bool {
        self.open.get(of).is_some_and(|open| open.also_to_channel)
    }

    pub fn toggle_channel(&mut self, of: &ConversationRef) {
        let open = self.open.entry(of.clone()).or_default();
        open.also_to_channel = !open.also_to_channel;
    }

    /// Send what is typed, or the change made to a message.
    pub fn send(&mut self, of: &ConversationRef) -> Vec<Wanted> {
        let Some(open) = self.open.get(of) else {
            return Vec::new();
        };
        let over = open
            .shown()
            .text
            .chars()
            .count()
            .saturating_sub(MAX_MESSAGE_LEN);
        if over > 0 {
            return vec![Wanted::Explain(words::too_long(over, MAX_MESSAGE_LEN))];
        }
        let (Some(edit), ConversationRef::Channel { channel, .. }) = (&open.edit, of) else {
            let text = open.shown().text.clone();
            if let Some(open) = self.open.get_mut(of) {
                open.sending = Some(text);
                open.recalling = None;
            }
            return self.step(of, ComposerEvent::Submitted);
        };
        let draft = &edit.field.text;
        if !draft.is_sendable() {
            return Vec::new();
        }
        let request = ChannelMessageRequest::ChannelMessageEdit {
            channel: channel.clone(),
            message_id: edit.message.clone(),
            body: draft.text.clone(),
        };
        vec![Wanted::Ask(Box::new(Ask {
            of: of.clone(),
            asked: Asked::Edit,
            request: IpcRequest::Community(CommunityRequest::Messages(request)),
        }))]
    }

    /// A request of `of` broke off: whether it was done is not known.
    pub fn unanswered(&mut self, of: &ConversationRef) -> Vec<Wanted> {
        self.step(of, ComposerEvent::Unanswered)
    }

    /// Take the answer to a request. A review is not one: it is given here
    /// once the user decided.
    pub fn answered(
        &mut self,
        of: &ConversationRef,
        asked: Asked,
        answer: Result<serde_json::Value, ClientError>,
    ) -> Vec<Wanted> {
        let Some(open) = self.open.get_mut(of) else {
            return Vec::new();
        };
        let answer = match answer {
            Ok(answer) => answer,
            Err(ClientError::Daemon { code, message, .. }) => {
                return match asked {
                    Asked::Edit => vec![Wanted::Explain(message)],
                    Asked::Send if code == STALE => self.step(of, ComposerEvent::Unanswered),
                    Asked::Save | Asked::Send | Asked::Read => {
                        self.step(of, ComposerEvent::Refused(message))
                    }
                }
            }
            Err(ClientError::Timeout { .. }) if asked != Asked::Edit => {
                return self.step(of, ComposerEvent::Unanswered);
            }
            Err(_) if asked != Asked::Edit => {
                open.unanswered = true;
                return Vec::new();
            }
            Err(error) => return vec![Wanted::Explain(error.to_string())],
        };
        let event = match asked {
            Asked::Edit => {
                open.edit = None;
                return Vec::new();
            }
            Asked::Send => {
                open.also_to_channel = false;
                if let Some(text) = open.sending.take().filter(|text| !text.is_empty()) {
                    if open.sent.len() == RECALLED {
                        open.sent.remove(0);
                    }
                    open.sent.push(text);
                }
                Some(ComposerEvent::Sent)
            }
            Asked::Save => serde_json::from_value(answer)
                .map(ComposerEvent::Saved)
                .ok(),
            Asked::Read => serde_json::from_value(answer).map(ComposerEvent::Read).ok(),
        };
        // An answer that cannot be read says nothing: the draft does.
        self.step(of, event.unwrap_or(ComposerEvent::Unanswered))
    }

    /// Forget everything typed. The Host has it.
    pub fn clear(&mut self) {
        self.open.clear();
    }

    /// We no longer hold `community`, and the Host has no drafts of it.
    pub fn forget(&mut self, community: &str) {
        self.open.retain(|of, _| of.community() != Some(community));
    }

    fn step(&mut self, of: &ConversationRef, event: ComposerEvent) -> Vec<Wanted> {
        let open = self.open.entry(of.clone()).or_default();
        let next = std::mem::take(&mut open.composer).step(event);
        open.composer = next.next;
        let also_to_channel = open.also_to_channel;
        let conversation = of.clone();
        next.effects
            .into_iter()
            .map(|effect| {
                let (asked, request) = match effect {
                    ComposerEffect::Explain(why) => return Wanted::Explain(why),
                    ComposerEffect::Save { from, draft } => (
                        Asked::Save,
                        IpcRequest::Draft(DraftRequest::Save {
                            conversation: conversation.clone(),
                            from,
                            draft,
                        }),
                    ),
                    ComposerEffect::Read => (
                        Asked::Read,
                        IpcRequest::Draft(DraftRequest::Get {
                            conversation: conversation.clone(),
                        }),
                    ),
                    ComposerEffect::Send { revision, draft } => (
                        Asked::Send,
                        send(conversation.clone(), draft, revision, also_to_channel),
                    ),
                };
                Wanted::Ask(Box::new(Ask {
                    of: conversation.clone(),
                    asked,
                    request,
                }))
            })
            .collect()
    }

    /// How many rows the composer of `of` takes, its title included.
    #[must_use]
    pub fn height(&self, of: &ConversationRef, width: u16) -> u16 {
        let lines = self
            .text(of)
            .map_or(1, |draft| wrap(&draft.text, cells(width)).len());
        u16::try_from(lines.clamp(1, LINES)).unwrap_or(1) + 1
    }

    /// Draw the composer of `of` under its title, which says `where_to`.
    /// Returns where the cursor goes while writing.
    pub fn draw(
        &self,
        of: &ConversationRef,
        where_to: &str,
        writing: bool,
        theme: &Theme,
        area: Rect,
        buffer: &mut Buffer,
    ) -> Option<Position> {
        let empty = Draft::default();
        let open = self.open.get(of);
        let draft = open.map_or(&empty, Open::shown);
        // Where one types is a well: a ground one tone off, with no frame.
        buffer.set_style(area, theme.fill(Token::Well));
        let muted = theme.text(Token::Faint);
        let accent = theme.text(if writing { Token::Accent } else { Token::Muted });
        let mut title = match open {
            Some(open) if open.edit.is_some() => words::CHANGE_MESSAGE.to_owned(),
            Some(_) if draft.reply_to.is_some() => words::reply(where_to),
            _ => words::message(where_to),
        };
        if matches!(of, ConversationRef::Thread { .. }) {
            let mark = theme.glyph(if self.goes_to_channel(of) {
                Glyph::Checked
            } else {
                Glyph::Unchecked
            });
            title = format!("{title}   {mark} {}", words::ALSO_TO_CHANNEL);
        }
        let length = draft.text.chars().count();
        if length > MAX_MESSAGE_LEN {
            title = format!("{title}   {}", words::length(length, MAX_MESSAGE_LEN));
        }
        let cells = cells(area.width);
        let [head, body] = [
            Rect {
                height: area.height.min(1),
                ..area
            },
            Rect {
                y: area.y + area.height.min(1),
                height: area.height.saturating_sub(1),
                ..area
            },
        ];
        Line::styled(fit(&title, usize::from(area.width), theme), accent).render(head, buffer);
        let (line, column) = on_screen(&draft.text, caret(draft), cells);
        let rows = usize::from(body.height);
        let first = (line + 1).saturating_sub(rows);
        let style = theme.text(Token::Body);
        if draft.text.is_empty() && !writing {
            Line::styled(fit(words::WRITE_HERE, cells, theme), muted).render(body, buffer);
        }
        // Every byte stays where it was typed. Markup recedes and what it
        // marks looks as it will when read, except in the paragraph being
        // written, which is plain.
        let said = marks::said(&draft.text);
        let writing_in = if writing {
            marks::paragraph(&draft.text, caret(draft))
        } else {
            0..0
        };
        for (y, range) in
            (body.top()..body.bottom()).zip(wrap(&draft.text, cells).into_iter().skip(first))
        {
            let plain = writing_in.start <= range.start && range.end <= writing_in.end;
            let spans: Vec<Span<'static>> = if plain {
                let text = draft.text.get(range).unwrap_or_default().to_owned();
                vec![Span::styled(text, style)]
            } else {
                marks::parts(&range, &said)
                    .into_iter()
                    .map(|(part, look)| {
                        let text = draft.text.get(part).unwrap_or_default().to_owned();
                        let style = look.map_or(muted, |look| crate::content::style(look, theme));
                        Span::styled(text, style)
                    })
                    .collect()
            };
            Line::from(spans).render(
                Rect {
                    y,
                    height: 1,
                    ..body
                },
                buffer,
            );
        }
        let y = body.y + u16::try_from(line - first.min(line)).ok()?;
        let x = body.x + u16::try_from(column).ok()?;
        (writing && !body.is_empty()).then_some(Position { x, y })
    }
}

/// The cells of a line of text: the last one is the cursor's.
#[must_use]
pub fn cells(width: u16) -> usize {
    usize::from(width.saturating_sub(1)).max(1)
}

/// The request that sends `draft`, which the Host holds at `revision`.
fn send(of: ConversationRef, draft: Draft, revision: u64, also_to_channel: bool) -> IpcRequest {
    let (body, reply_to, draft) = (draft.text, draft.reply_to, Some(revision));
    match of {
        ConversationRef::Channel { community, channel } => {
            let request = ChannelMessageRequest::ChannelSend {
                community,
                channel,
                body,
                reply_to,
                draft,
            };
            IpcRequest::Community(CommunityRequest::Messages(request))
        }
        ConversationRef::Thread { community, thread } => {
            let request = RichRequest::ThreadSend {
                community,
                thread_id: thread,
                body,
                also_to_channel,
                draft,
            };
            IpcRequest::Community(CommunityRequest::Rich(request))
        }
        ConversationRef::Dm { peer_key } => dm::Send {
            peer_key,
            body,
            reply_to,
            draft,
        }
        .into(),
        ConversationRef::GroupDm { group_id } => group_dm::Send {
            group_id,
            body,
            reply_to,
            draft,
        }
        .into(),
    }
}

/// Tell the Host whether the composer of `of` holds text. It decides what
/// others are shown. A thread shows nobody typing.
#[must_use]
pub fn typing(of: &ConversationRef, typing: bool) -> Option<IpcRequest> {
    Some(match of.clone() {
        ConversationRef::Channel { community, channel } => {
            let request = ChannelMessageRequest::ChannelTyping {
                community,
                channel,
                typing,
            };
            IpcRequest::Community(CommunityRequest::Messages(request))
        }
        ConversationRef::Dm { peer_key } => dm::Typing { peer_key, typing }.into(),
        ConversationRef::GroupDm { group_id } => group_dm::Typing { group_id, typing }.into(),
        ConversationRef::Thread { .. } => return None,
    })
}

#[cfg(test)]
#[path = "composer_tests.rs"]
mod tests;
