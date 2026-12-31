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

#[cfg(test)]
#[path = "review_tests.rs"]
mod tests;

/// What Enter does now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum On {
    /// First, so that Enter by habit does nothing.
    #[default]
    Cancel,
    Acknowledge,
    Text,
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
    first_fact: usize,
    facts_shown: usize,
    facts_total: usize,
    controls: Vec<(Rect, On)>,
}

impl Review {
    #[must_use]
    pub fn new(review: IntentReview, after: Option<After>) -> Self {
        let on = if matches!(
            review.proof,
            ProofRequired::TypeSubject | ProofRequired::Passphrase
        ) {
            On::Text
        } else {
            On::Cancel
        };
        Self {
            held: review,
            after,
            on,
            acknowledged: false,
            typed: Field::default(),
            passphrase: Zeroizing::default(),
            first_fact: 0,
            facts_shown: 0,
            facts_total: 0,
            controls: Vec::new(),
        }
    }

    /// Whether letters are text for its proof.
    #[must_use]
    pub fn takes_text(&self) -> bool {
        self.on == On::Text
            && matches!(
                self.held.proof,
                ProofRequired::TypeSubject | ProofRequired::Passphrase
            )
    }

    pub fn focus_named(&mut self, key: &str) -> bool {
        self.on = match key {
            "cancel" => On::Cancel,
            "commit" => On::Commit,
            "acknowledge" if self.held.proof == ProofRequired::Acknowledge => On::Acknowledge,
            "typed" if self.held.proof == ProofRequired::TypeSubject => On::Text,
            "passphrase" if self.held.proof == ProofRequired::Passphrase => On::Text,
            _ => return false,
        };
        true
    }

    pub fn click(&mut self, cell: (u16, u16)) -> bool {
        let Some((_, on)) = self
            .controls
            .iter()
            .find(|(area, _)| area.contains(cell.into()))
        else {
            return false;
        };
        self.on = *on;
        true
    }

    pub fn insert(&mut self, text: &str) {
        if !self.takes_text() {
            return;
        }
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
            Action::PageDown | Action::HalfPageDown => {
                let step = if action == Action::HalfPageDown {
                    self.facts_shown / 2
                } else {
                    self.facts_shown
                };
                self.first_fact = self
                    .first_fact
                    .saturating_add(step.max(1))
                    .min(self.facts_total.saturating_sub(self.facts_shown));
            }
            Action::PageUp | Action::HalfPageUp => {
                let step = if action == Action::HalfPageUp {
                    self.facts_shown / 2
                } else {
                    self.facts_shown
                };
                self.first_fact = self.first_fact.saturating_sub(step.max(1));
            }
            Action::First => self.first_fact = 0,
            Action::Last => self.first_fact = self.facts_total.saturating_sub(self.facts_shown),
            Action::Next | Action::Previous => {
                let mut order = vec![On::Cancel, On::Commit];
                if self.held.proof == ProofRequired::Acknowledge {
                    order.insert(1, On::Acknowledge);
                } else if matches!(
                    self.held.proof,
                    ProofRequired::TypeSubject | ProofRequired::Passphrase
                ) {
                    order.insert(1, On::Text);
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
                On::Text => {}
            },
            Action::DeleteCharacterBack
                if self.takes_text() && self.held.proof == ProofRequired::Passphrase =>
            {
                self.passphrase.pop();
            }
            _ if self.takes_text() => {
                self.typed
                    .write(|editor, draft| editor.apply(action, draft, usize::MAX));
            }
            _ => {}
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
                node.bounds = self.control_bounds(On::Acknowledge);
                node.actions = vec!["accept"];
                children.push(node);
            }
            ProofRequired::TypeSubject => {
                let asked = Safe::line(self.held.subject.typed_name());
                let asks = format!("{}: {}", words::TYPE_TO_CONFIRM, asked.as_str());
                let mut node = Node::new("typed", Role::Composer, asks);
                node.actions = vec!["insert"];
                node.value = Some(self.typed.text.text.clone());
                node.focused = focused && self.on == On::Text;
                node.bounds = self.control_bounds(On::Text);
                children.push(node);
            }
            ProofRequired::Passphrase => {
                let mut node =
                    Node::new("passphrase", Role::Composer, words::PASSPHRASE_TO_CONFIRM);
                node.actions = vec!["insert"];
                node.focused = focused && self.on == On::Text;
                node.bounds = self.control_bounds(On::Text);
                children.push(node);
            }
        }
        for (on, key, label) in [
            (On::Cancel, "cancel", words::CANCEL),
            (On::Commit, "commit", words::COMMIT),
        ] {
            let mut node = Node::new(key, Role::Item, label);
            node.selected = Some(self.on == on);
            node.focused = focused && self.on == on;
            node.bounds = self.control_bounds(on);
            node.actions = vec!["accept"];
            children.push(node);
        }
        let named = format!("{}: {}", words::CONFIRM, name.as_str());
        let mut dialog = Node::new(key, Role::Dialog, named).at(area);
        if !self.held.cancel_sends {
            dialog.actions = vec!["escape"];
        }
        dialog.with(children)
    }

    fn control_bounds(&self, on: On) -> Rect {
        self.controls
            .iter()
            .find(|(_, control)| *control == on)
            .map_or(Rect::default(), |(area, _)| *area)
    }

    pub fn draw(&mut self, theme: &Theme, area: Rect, buffer: &mut Buffer) -> Option<Position> {
        let area = area.intersection(*buffer.area());
        let name = Safe::line(&title(&self.held));
        let lines = self.lines(usize::from(area.width.saturating_sub(2)));
        self.facts_total = lines.len();
        self.facts_shown = usize::from(area.height.saturating_sub(5));
        self.first_fact = self
            .first_fact
            .min(self.facts_total.saturating_sub(self.facts_shown));
        let note = if self.facts_total > self.facts_shown && self.facts_shown > 0 {
            words::range(
                self.first_fact + 1,
                (self.first_fact + self.facts_shown).min(self.facts_total),
                self.facts_total,
            )
        } else {
            String::new()
        };
        let inside = framed(
            &format!("{}: {}", words::CONFIRM, name.as_str()),
            &note,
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
        for (y, line) in (facts.top()..facts.bottom()).zip(lines.into_iter().skip(self.first_fact))
        {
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
            y: proof.y + proof.height.saturating_sub(1),
            height: proof.height.min(1),
            ..proof
        };
        let cursor = self.draw_proof(theme, proof, lower, buffer);
        self.controls.clear();
        if self.held.proof == ProofRequired::Acknowledge {
            self.controls.push((lower, On::Acknowledge));
        } else if matches!(
            self.held.proof,
            ProofRequired::TypeSubject | ProofRequired::Passphrase
        ) {
            self.controls.push((lower, On::Text));
        }
        let button = |on: On, text: &str| {
            let chosen = self.on == on;
            let mark = if chosen { theme.glyph(Glyph::Bar) } else { " " };
            // The one chosen is a filled word; the one that acts is in the
            // tone of what cannot be undone.
            let filled = theme.weight(Modifier::BOLD | Modifier::REVERSED);
            let style = match (chosen, on) {
                (true, On::Commit) => theme.text(Token::Error).patch(filled),
                (true, On::Cancel | On::Acknowledge | On::Text) => {
                    theme.state(State::Focused).patch(filled)
                }
                (false, _) => theme.text(Token::Muted),
            };
            Span::styled(format!("{mark}[{text}]"), style)
        };
        let [cancel, commit] =
            Layout::horizontal([Constraint::Fill(1), Constraint::Fill(1)]).areas(buttons);
        Line::from(button(On::Cancel, words::CANCEL)).render(cancel, buffer);
        Line::from(button(On::Commit, words::COMMIT)).render(commit, buffer);
        self.controls
            .extend([(cancel, On::Cancel), (commit, On::Commit)]);
        cursor.filter(|_| self.takes_text())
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
