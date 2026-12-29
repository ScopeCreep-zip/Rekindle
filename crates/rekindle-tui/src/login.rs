//! The unlock prompt: all that is drawn while Rekindle is locked.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::text::Line;
use ratatui::widgets::Widget;
use rekindle_ipc::protocol::IpcRequest;
use rekindle_types::dto::identity::IdentitySummary;
use zeroize::Zeroizing;

use crate::pane::timeline::say;
use crate::text::Safe;
use crate::theme::ThemeManager;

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
            KeyCode::Char('u') if key.modifiers == KeyModifiers::CONTROL => {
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

    pub fn draw(&self, theme: &ThemeManager, area: Rect, buffer: &mut Buffer) -> Option<Position> {
        let Some(identities) = &self.identities else {
            say("Rekindle is locked.", theme, area, buffer);
            return None;
        };
        if identities.is_empty() {
            let text = concat!(
                "There is no identity on this device yet. Make one with: ",
                rekindle_client::cli_cmd!("identity create")
            );
            say(text, theme, area, buffer);
            return None;
        }
        let mut lines = vec![(
            "Rekindle is locked".to_owned(),
            theme.style("keyword").bold(),
        )];
        for (at, identity) in identities.iter().enumerate() {
            let mark = if at == self.chosen { ">" } else { " " };
            let name = Safe::line(&identity.display_name);
            let text = format!("{mark} {}  {}", name.as_str(), identity.fingerprint);
            let style = if at == self.chosen {
                theme.style("keyword")
            } else {
                theme.style("muted")
            };
            lines.push((text, style));
        }
        let lead = "Passphrase: ";
        let stars = "*".repeat(self.passphrase.chars().count());
        lines.push((format!("{lead}{stars}"), theme.focused_border()));
        lines.push(if self.busy {
            ("Unlocking".to_owned(), theme.style("muted"))
        } else {
            let why = self.why.clone().unwrap_or_default();
            (why, theme.style("error_style"))
        });
        let height = u16::try_from(lines.len()).unwrap_or(area.height);
        let top = area.y + area.height.saturating_sub(height) / 3;
        let left = area.x + area.width / 4;
        let row = |y: u16| Rect::new(left, y, area.right().saturating_sub(left), 1);
        let field = top + height.saturating_sub(2);
        for (y, (text, style)) in (top..area.bottom()).zip(lines) {
            Line::styled(text, style).render(row(y), buffer);
        }
        let typed = u16::try_from(lead.len() + stars.len()).unwrap_or(u16::MAX);
        (!self.busy && field < area.bottom()).then_some(Position {
            x: left
                .saturating_add(typed)
                .min(area.right().saturating_sub(1)),
            y: field,
        })
    }
}
