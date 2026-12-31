//! A channel, a thread, a DM or a group: its messages over its composer. A
//! voice room is its channel with who is in it above.

use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::Widget;
use rekindle_types::dto::community_capability::ChannelCapability;
use rekindle_types::subscription_events::{ConversationRef, VoiceScope};
use rekindle_workspace::target::Target;

use super::composer::Composers;
use super::list::{fit, width};
use super::timeline::Timeline;
use crate::input::action::Selected;
use crate::store::message::Body;
use crate::store::Store;
use crate::text::Safe;
use crate::tokens::{Chrome, Glyph, Theme, Token};
use crate::words::message as words;

/// What a pane is drawn from.
#[derive(Clone, Copy)]
pub struct Shown<'a> {
    pub store: &'a Store,
    pub composers: &'a Composers,
    pub theme: &'a Theme,
    /// The pane has the keys.
    pub focused: bool,
    /// They are text for its composer.
    pub writing: bool,
}

/// Draw `of` in `area`. Returns where the cursor goes while writing.
pub fn draw(
    timeline: &mut Timeline,
    target: &Target,
    of: &ConversationRef,
    shown: Shown<'_>,
    area: Rect,
    buffer: &mut Buffer,
) -> Option<Position> {
    let refusal = refusal(of, shown.store);
    let composer = if refusal.is_some() {
        1
    } else {
        // The messages keep at least half of a small pane.
        shown
            .composers
            .height(of, area.width)
            .min((area.height / 2).max(1))
    };
    let room = u16::from(matches!(target, Target::Voice { .. }));
    let [who, messages, between, write] = Layout::vertical([
        Constraint::Length(room),
        Constraint::Fill(1),
        Constraint::Length(1),
        Constraint::Length(composer),
    ])
    .areas(area);
    if let Target::Voice { community, channel } = target {
        let scope = VoiceScope::Community {
            community: community.as_str().to_owned(),
            channel: channel.as_str().to_owned(),
        };
        let people = participants(&scope, shown.store, shown.theme);
        let line = fit(&people, usize::from(who.width), shown.theme);
        Line::styled(line, shown.theme.text(Token::Muted)).render(who, buffer);
    }
    timeline.draw(
        of,
        shown.focused,
        shown.store,
        shown.theme,
        messages,
        buffer,
    );
    rule(&typing(of, shown.store), shown.theme, between, buffer);
    if let Some(why) = refusal {
        let line = fit(why.as_str(), usize::from(write.width), shown.theme);
        Line::styled(line, shown.theme.text(Token::Muted)).render(write, buffer);
        return None;
    }
    let where_to = shown
        .store
        .title(target)
        .unwrap_or_else(|| Safe::line(words::HERE));
    shown.composers.draw(
        of,
        where_to.as_str(),
        shown.writing,
        shown.theme,
        write,
        buffer,
    )
}

/// The line between the messages and the composer, which says who is typing.
fn rule(text: &str, theme: &Theme, area: Rect, buffer: &mut Buffer) {
    let cells = usize::from(area.width);
    let text = fit(text, cells, theme);
    let rest = cells.saturating_sub(width(&text));
    let divider = match theme.chrome() {
        Chrome::Quiet => " ".repeat(rest),
        Chrome::Pipes => theme.glyph(Glyph::Rule).repeat(rest),
    };
    Line::from(vec![
        Span::styled(text, theme.text(Token::Muted)),
        Span::styled(divider, theme.text(Token::Line)),
    ])
    .render(area, buffer);
}

fn typing(of: &ConversationRef, store: &Store) -> String {
    let Some(conversation) = store.conversation(of) else {
        return String::new();
    };
    let names: Vec<&str> = conversation.typing().map(Safe::as_str).collect();
    words::typing(&names)
}

fn participants(scope: &VoiceScope, store: &Store, theme: &Theme) -> String {
    let Some(room) = store
        .room(scope)
        .filter(|room| !room.participants.is_empty())
    else {
        return words::NOBODY_IN_ROOM.to_owned();
    };
    let names: Vec<String> = room
        .participants
        .iter()
        .map(|person| {
            let name = Safe::line(&person.display_name);
            let is = |who: &[String]| who.contains(&person.pseudonym_key);
            let mark = if is(&room.deafened) {
                words::DEAFENED
            } else if is(&room.muted) {
                words::MUTED
            } else if is(&room.speaking) {
                words::SPEAKING
            } else {
                ""
            };
            let level = theme.glyph(room.mark(&person.pseudonym_key));
            format!("{level} {}{mark}", name.as_str())
        })
        .collect();
    names.join("  ")
}

/// Why nothing can be written in `of`, in the Host's words where it has some.
#[must_use]
pub fn refusal(of: &ConversationRef, store: &Store) -> Option<Safe> {
    if let ConversationRef::GroupDm { group_id } = of {
        let pending = store.group(group_id).is_some_and(|group| group.pending);
        return pending.then(|| Safe::line(words::ACCEPT_INVITE));
    }
    let community = store.community(of.community()?)?;
    let view = &community.view;
    if view.removed.is_some() {
        return Some(Safe::line(words::NOT_A_MEMBER));
    }
    let held = community.channel_of(of);
    let capability = match of {
        ConversationRef::Thread { .. } => ChannelCapability::SendInThreads,
        _ => ChannelCapability::SendMessages,
    };
    let locked = held
        .filter(|channel| channel.locked)
        .map(|channel| &channel.locked_reason);
    locked
        .or_else(|| held?.denied.get(&capability))
        .or(view.device_re_enrol.posting_disabled_reason.as_ref())
        .or(view.key_status.posting_disabled_reason.as_ref())
        .map(|why| Safe::line(why))
}

/// What can be done with the message under the cursor.
#[must_use]
pub fn selected(timeline: &Timeline, of: &ConversationRef, store: &Store) -> Option<Selected> {
    let row = timeline
        .selected(store.conversation(of)?)
        .filter(|row| row.is_message())?;
    let in_channel = matches!(of, ConversationRef::Channel { .. });
    let moderates = in_channel
        && of
            .community()
            .and_then(|key| store.community(key))
            .and_then(|community| community.channel_of(of))
            .is_some_and(|channel| {
                !channel
                    .denied
                    .contains_key(&ChannelCapability::ManageMessages)
            });
    let text = timeline.text(row);
    let has_text = text.is_some();
    let has_link = text.is_some_and(|text| {
        crate::content::may_link(text) && !crate::content::links(text).is_empty()
    });
    Some(Selected {
        has_link,
        own: row.own,
        sent: row.state.is_sent(),
        failed: row.state == rekindle_types::message::SendState::Failed,
        hidden: matches!(row.body, Body::Hidden(_)) && !has_text,
        has_file: row.file.is_some(),
        has_text,
        in_channel,
        may_moderate: moderates,
        may_pin: moderates,
    })
}
