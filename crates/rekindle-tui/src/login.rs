//! The unlock prompt: all that is drawn while Rekindle is locked.

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::text::Line;
use ratatui::widgets::Widget;
use rekindle_ipc::protocol::IpcRequest;
use rekindle_types::dto::identity::IdentitySummary;
use terminput::{KeyCode, KeyEvent, KeyModifiers};
use zeroize::Zeroizing;

use crate::overlay::framed;
use crate::pane::timeline::say;
use crate::text::Safe;
use crate::tokens::{Glyph, State, Theme, Token};
use crate::words::outside as words;
use crate::words::{Act, Moment};

#[derive(Default)]
pub struct Login {
    /// `None` until the Host named them.
    identities: Option<Vec<IdentitySummary>>,
    chosen: usize,
    passphrase: Zeroizing<String>,
    /// An answer is on its way.
    busy: bool,
    why: Option<String>,
}

impl Login {
    pub fn identities(&mut self, identities: Vec<IdentitySummary>) {
        self.chosen = self.chosen.min(identities.len().saturating_sub(1));
        self.identities = Some(identities);
    }

    pub fn refused(&mut self, why: String) {
        self.busy = false;
        self.why = Some(why);
    }

    pub fn insert(&mut self, text: &str) {
        self.passphrase.push_str(text.trim_end_matches('\n'));
    }

    /// Take a key. Returns the unlock it asks for.
    pub fn key(&mut self, key: KeyEvent) -> Option<IpcRequest> {
        if self.busy {
            return None;
        }
        let count = self.identities.as_ref().map_or(0, Vec::len);
        match key.code {
            KeyCode::Up => self.chosen = self.chosen.saturating_sub(1),
            KeyCode::Down => self.chosen = (self.chosen + 1).min(count.saturating_sub(1)),
            KeyCode::Backspace => {
                self.passphrase.pop();
            }
            KeyCode::Char('u') if key.modifiers == KeyModifiers::CTRL => {
                self.passphrase.clear();
            }
            KeyCode::Char(typed) if (key.modifiers - KeyModifiers::SHIFT).is_empty() => {
                self.passphrase.push(typed);
            }
            KeyCode::Enter if !self.passphrase.is_empty() => {
                let identity = self.identities.as_ref()?.get(self.chosen)?;
                let typed = std::mem::take(&mut self.passphrase);
                self.busy = true;
                self.why = None;
                return Some(IpcRequest::from(rekindle_ipc::protocol::identity::Unlock {
                    identity: identity.public_key.clone(),
                    proof: rekindle_types::unlock::UnlockProof::Passphrase(typed.as_str().into()),
                }));
            }
            _ => {}
        }
        None
    }

    pub fn draw(&self, theme: &Theme, area: Rect, buffer: &mut Buffer) -> Option<Position> {
        let Some(identities) = &self.identities else {
            say(words::LOCKED_WAITING, theme, area, buffer);
            return None;
        };
        if identities.is_empty() {
            say(words::NO_IDENTITY, theme, area, buffer);
            return None;
        }
        if area.width < 4 || area.height < 5 {
            say(words::IS_LOCKED, theme, area, buffer);
            return None;
        }
        let width = if area.width <= 40 {
            area.width
        } else {
            area.width.saturating_sub(4).min(76)
        };
        let gap = usize::from(area.height >= 7);
        let visible = usize::from(area.height.saturating_sub(4))
            .saturating_sub(gap)
            .max(1)
            .min(identities.len());
        let height = u16::try_from(visible + gap + 4)
            .unwrap_or(area.height)
            .min(area.height);
        let card = Rect::new(
            area.x + (area.width - width) / 2,
            area.y + (area.height - height) / 3,
            width,
            height,
        );
        let inside = framed(words::IS_LOCKED, "", theme, card, buffer);
        let mut lines = Vec::new();
        let first = self.chosen.saturating_sub(visible.saturating_sub(1));
        for (at, identity) in identities.iter().enumerate().skip(first).take(visible) {
            let chosen = at == self.chosen;
            let mark = if chosen { theme.glyph(Glyph::Bar) } else { " " };
            let name = Safe::line(&identity.display_name);
            let text = format!("{mark} {}  {}", name.as_str(), identity.fingerprint);
            let style = if chosen {
                theme.state(State::Focused)
            } else {
                theme.text(Token::Muted)
            };
            lines.push((text, style));
        }
        if gap > 0 {
            lines.push((String::new(), theme.text(Token::Body)));
        }
        // A secret shows nothing about itself, not even its length.
        let lead = words::PASSPHRASE_LEAD;
        lines.push((lead.to_owned(), theme.text(Token::Body)));
        lines.push(if self.busy {
            let unlocking = Act::Unlock.at(Moment::UnderWay);
            (unlocking.to_owned(), theme.text(Token::Muted))
        } else {
            let why = self.why.clone().unwrap_or_default();
            (why, theme.text(Token::Error))
        });
        let height = u16::try_from(lines.len()).unwrap_or(inside.height);
        let top = inside.y;
        let left = inside.x;
        let row = |y: u16| Rect::new(left, y, inside.width, 1);
        let field = top + height.saturating_sub(2);
        for (y, (text, style)) in (top..inside.bottom()).zip(lines) {
            Line::styled(text, style).render(row(y), buffer);
        }
        let hints = if self.busy {
            words::UNLOCKING_HINT
        } else if identities.len() > 1 && inside.width >= 44 {
            words::UNLOCK_CHOOSE_HINT
        } else {
            words::UNLOCK_HINT
        };
        Line::styled(hints, theme.text(Token::Muted)).render(
            Rect::new(inside.x, card.bottom() - 1, inside.width, 1),
            buffer,
        );
        // The cursor stays where the passphrase begins.
        let lead = crate::text::width(lead).0;
        (!self.busy && field < inside.bottom() && inside.width > 0).then_some(Position {
            x: left
                .saturating_add(lead)
                .min(inside.right().saturating_sub(1)),
            y: field,
        })
    }
}
