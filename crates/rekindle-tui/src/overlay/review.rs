//! A review the Host asks for. This shows what it states and takes the proof
//! it names; whether to ask is never decided here.

use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Widget;
use rekindle_client::review::{statements, title};
use rekindle_types::draft::Draft;
use rekindle_types::intent::{IntentProof, IntentReview, ProofRequired};
use zeroize::Zeroizing;

use super::{framed, input_line};
use crate::a11y::{Node, Role};
use crate::input::action::Action;
use crate::jobs::After;
use crate::pane::editor::Field;
use crate::pane::list::wrap;
use crate::text::Safe;
use crate::tokens::{Glyph, State, Theme, Token};
use crate::words::overlay as words;

/// What Enter does now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum On {
    /// First, so that Enter by habit does nothing.
    #[default]
    Cancel,
    Acknowledge,
    Commit,
}

/// How a review ended.
#[derive(Debug)]
pub enum Verdict {
    Cancelled,
    Proved(IntentProof),
}

pub struct Review {
    /// The review the Host holds.
    pub held: IntentReview,
    /// What its answer is for. `None` when the Host began it, not a request
    /// of ours.
    pub after: Option<After>,
    on: On,
    acknowledged: bool,
    typed: Field,
    /// Not in a [`Field`]: its undo would keep copies.
    passphrase: Zeroizing<String>,
}

impl Review {
    #[must_use]
    pub fn new(review: IntentReview, after: Option<After>) -> Self {
        Self {
            held: review,
            after,
            on: On::default(),
            acknowledged: false,
            typed: Field::default(),
            passphrase: Zeroizing::default(),
        }
    }

    /// Whether letters are text for its proof.
    #[must_use]
    pub fn takes_text(&self) -> bool {
        matches!(
            self.held.proof,
            ProofRequired::TypeSubject | ProofRequired::Passphrase
        )
    }

    pub fn insert(&mut self, text: &str) {
        match self.held.proof {
            ProofRequired::TypeSubject => {
                self.typed
                    .write(|editor, draft| Some(editor.insert(text.trim_end(), draft)));
            }
            ProofRequired::Passphrase => self.passphrase.push_str(text.trim_end_matches('\n')),
            ProofRequired::None | ProofRequired::Commit | ProofRequired::Acknowledge => {}
        }
    }

    /// Run `action`. Returns how the review ends, when it does.
    pub fn apply(&mut self, action: Action) -> Option<Verdict> {
        match action {
            Action::Next | Action::Previous => {
                let mut order = vec![On::Cancel, On::Commit];
                if self.held.proof == ProofRequired::Acknowledge {
                    order.insert(1, On::Acknowledge);
                }
                let at = order.iter().position(|on| *on == self.on).unwrap_or(0);
                let step = if action == Action::Next {
                    1
                } else {
                    order.len() - 1
                };
                self.on = order[(at + step) % order.len()];
            }
            Action::Accept => match self.on {
                On::Cancel => return Some(Verdict::Cancelled),
                On::Acknowledge => self.acknowledged = !self.acknowledged,
                On::Commit => return self.proof().map(Verdict::Proved),
            },
            Action::DeleteCharacterBack if self.held.proof == ProofRequired::Passphrase => {
                self.passphrase.pop();
            }
            _ => {
                self.typed
                    .write(|editor, draft| editor.apply(action, draft, usize::MAX));
            }
        }
        None
    }

    /// The proof, when it is complete.
    fn proof(&self) -> Option<IntentProof> {
        let typed = &self.typed.text.text;
        match self.held.proof {
            ProofRequired::None | ProofRequired::Commit => Some(IntentProof::Commit),
            ProofRequired::Acknowledge => self.acknowledged.then_some(IntentProof::Acknowledged),
            ProofRequired::TypeSubject => {
                (!typed.is_empty()).then(|| IntentProof::Typed(typed.clone()))
            }
            ProofRequired::Passphrase => (!self.passphrase.is_empty())
                .then(|| IntentProof::Passphrase(self.passphrase.clone())),
        }
    }

    /// The rows it needs in `width` cells.
    #[must_use]
    pub fn height(&self, width: u16) -> usize {
        self.lines(usize::from(width.saturating_sub(4))).len() + 5
    }

    fn lines(&self, cells: usize) -> Vec<String> {
        statements(&self.held)
            .iter()
            .flat_map(|said| {
                let said = Safe::block(said);
                wrap(said.as_str(), cells.saturating_sub(2))
                    .into_iter()
                    .enumerate()
                    .map(|(at, range)| {
                        let lead = if at == 0 { "- " } else { "  " };
                        let line = said.as_str().get(range).unwrap_or_default();
                        format!("{lead}{line}")
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// The review as a node: everything it states, the proof it takes, and
    /// its two answers, the one Enter gives having the keyboard. A
    /// passphrase is a place to type with no value: nothing of it is said.
    #[must_use]
    pub fn node(&self, key: String, area: Rect, focused: bool) -> Node {
        let name = Safe::line(&title(&self.held));
        let mut children: Vec<Node> = statements(&self.held)
            .iter()
            .enumerate()
            .map(|(at, said)| {
                let said = Safe::block(said);
                Node::new(format!("said{at}"), Role::Item, said.as_str())
            })
            .collect();
        match self.held.proof {
            ProofRequired::None | ProofRequired::Commit => {}
            ProofRequired::Acknowledge => {
                let said = self.held.acknowledgement.as_deref().unwrap_or_default();
                let mut node = Node::new("acknowledge", Role::Item, Safe::line(said).as_str());
                node.selected = Some(self.acknowledged);
                node.focused = focused && self.on == On::Acknowledge;
                children.push(node);
            }
            ProofRequired::TypeSubject => {
                let asked = Safe::line(self.held.subject.typed_name());
                let asks = format!("{}: {}", words::TYPE_TO_CONFIRM, asked.as_str());
                let mut node = Node::new("typed", Role::Composer, asks);
                node.value = Some(self.typed.text.text.clone());
                children.push(node);
            }
            ProofRequired::Passphrase => {
                children.push(Node::new(
                    "passphrase",
                    Role::Composer,
                    words::PASSPHRASE_TO_CONFIRM,
                ));
            }
        }
        for (on, key, label) in [
            (On::Cancel, "cancel", words::CANCEL),
            (On::Commit, "commit", words::COMMIT),
        ] {
            let mut node = Node::new(key, Role::Item, label);
            node.selected = Some(self.on == on);
            node.focused = focused && self.on == on;
            node.actions = vec!["accept"];
            children.push(node);
        }
        let named = format!("{}: {}", words::CONFIRM, name.as_str());
        let mut dialog = Node::new(key, Role::Dialog, named).at(area);
        dialog.actions = vec!["escape"];
        dialog.with(children)
    }

    pub fn draw(&self, theme: &Theme, area: Rect, buffer: &mut Buffer) -> Option<Position> {
        let name = Safe::line(&title(&self.held));
        let inside = framed(
            &format!("{}: {}", words::CONFIRM, name.as_str()),
            "",
            theme,
            area,
            buffer,
        );
        let [facts, proof, buttons] = Layout::vertical([
            Constraint::Fill(1),
            Constraint::Length(2),
            Constraint::Length(1),
        ])
        .areas(inside);
        for (y, line) in (facts.top()..facts.bottom()).zip(self.lines(usize::from(facts.width))) {
            Line::styled(line, theme.text(Token::Body)).render(
                Rect {
                    y,
                    height: 1,
                    ..facts
                },
                buffer,
            );
        }
        let lower = Rect {
            y: proof.bottom().saturating_sub(1),
            height: 1,
            ..proof
        };
        let cursor = self.draw_proof(theme, proof, lower, buffer);
        let button = |on: On, text: &str| {
            let chosen = self.on == on;
            let mark = if chosen { theme.glyph(Glyph::Bar) } else { " " };
            // The one chosen is a filled word; the one that acts is in the
            // tone of what cannot be undone.
            let filled = theme.weight(Modifier::BOLD | Modifier::REVERSED);
            let style = match (chosen, on) {
                (true, On::Commit) => theme.text(Token::Error).patch(filled),
                (true, On::Cancel | On::Acknowledge) => theme.state(State::Focused).patch(filled),
                (false, _) => theme.text(Token::Muted),
            };
            Span::styled(format!("{mark}[{text}]"), style)
        };
        Line::from(vec![
            button(On::Cancel, words::CANCEL),
            Span::raw("   "),
            button(On::Commit, words::COMMIT),
        ])
        .render(buttons, buffer);
        cursor
    }

    fn draw_proof(
        &self,
        theme: &Theme,
        area: Rect,
        lower: Rect,
        buffer: &mut Buffer,
    ) -> Option<Position> {
        let body = theme.text(Token::Body);
        let lead = format!("{} ", theme.glyph(Glyph::Bar));
        match self.held.proof {
            ProofRequired::None | ProofRequired::Commit => None,
            ProofRequired::Acknowledge => {
                let said = self.held.acknowledgement.as_deref().unwrap_or_default();
                let mark = theme.glyph(if self.acknowledged {
                    Glyph::Checked
                } else {
                    Glyph::Unchecked
                });
                let line = format!("{mark} {}", Safe::line(said).as_str());
                let style = if self.on == On::Acknowledge {
                    theme
                        .state(State::Focused)
                        .patch(theme.weight(Modifier::REVERSED))
                } else {
                    theme.text(Token::Accent)
                };
                Line::styled(line, style).render(lower, buffer);
                None
            }
            ProofRequired::TypeSubject => {
                let name = Safe::line(self.held.subject.typed_name());
                let asks = format!("{}: {}", words::TYPE_TO_CONFIRM, name.as_str());
                Line::styled(asks, body).render(area, buffer);
                input_line(&lead, &self.typed.text, theme, lower, buffer)
            }
            ProofRequired::Passphrase => {
                Line::styled(words::PASSPHRASE_TO_CONFIRM, body).render(area, buffer);
                // A secret shows nothing about itself, not even its length.
                input_line(&lead, &Draft::default(), theme, lower, buffer)
            }
        }
    }
}
