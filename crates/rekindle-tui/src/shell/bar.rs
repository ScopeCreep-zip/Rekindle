//! One row of things to go to: the sessions, the tabs, and the minimised
//! panes.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Widget;
use rekindle_types::attention::Unread;

use super::Hit;
use crate::a11y::{Node, Role};
use crate::pane::list::badge;
use crate::text::{cut, width, Cells, Keep};
use crate::tokens::{Glyph, State, Theme, Token};

/// The longest name before it is cut.
const LONGEST: Cells = Cells(24);

#[derive(Clone)]
pub struct Label {
    pub hit: Hit,
    pub text: String,
    pub unread: Unread,
    /// It is the one shown.
    pub current: bool,
}

/// Draw `labels` in `area`, the current one always among them. Returns where
/// each can be clicked, and every label as a node, drawn or not: one that
/// did not fit has no bounds.
pub fn draw(
    lead: &str,
    labels: Vec<Label>,
    theme: &Theme,
    area: Rect,
    buffer: &mut Buffer,
) -> (Vec<(Rect, Hit)>, Vec<Node>) {
    let mut nodes: Vec<Node> = labels
        .iter()
        .map(|label| {
            let count = badge(label.unread);
            let mut node = Node::new(label.hit.key(), Role::Tab, label.text.as_str());
            node.selected = Some(label.current);
            node.unread = count.trim_start_matches('@').parse().unwrap_or(0);
            node.actions = vec!["open"];
            if matches!(label.hit, Hit::Destination(_)) {
                node.actions.push("close-tab");
            }
            node
        })
        .collect();
    let muted = theme.text(Token::Muted);
    let more = theme.glyph(Glyph::Cut);
    let room = usize::from(area.width).saturating_sub(usize::from(cells(lead)) + 2);
    let texts: Vec<String> = labels
        .iter()
        .map(|label| {
            let count = badge(label.unread);
            let budget = room
                .saturating_sub(2 + usize::from(cells(&count)) + usize::from(!count.is_empty()));
            let budget = Cells(u16::try_from(budget).unwrap_or(u16::MAX).min(LONGEST.0));
            let name = cut(&label.text, budget, Keep::Start, more);
            let text = if count.is_empty() {
                name.into_owned()
            } else {
                format!("{name} {count}")
            };
            if label.current {
                format!("[{text}]")
            } else {
                format!(" {text} ")
            }
        })
        .collect();
    let current = labels.iter().position(|label| label.current).unwrap_or(0);
    // Labels leave on the left until the current one fits.
    let first = (0..=current)
        .find(|first| {
            texts.get(*first..=current).is_none_or(|shown| {
                shown
                    .iter()
                    .map(|text| usize::from(cells(text)))
                    .sum::<usize>()
                    <= room
            })
        })
        .unwrap_or(current);
    let mut spans = vec![Span::styled(lead.to_owned(), muted)];
    let mut x = area.x.saturating_add(cells(lead));
    // An end where labels are missing is marked.
    if first > 0 {
        spans.push(Span::styled(more, muted));
        x = x.saturating_add(cells(more));
    }
    let mut hits = Vec::new();
    for (at, (label, text)) in labels.into_iter().zip(texts).enumerate().skip(first) {
        let taken = cells(&text);
        if x.saturating_add(taken) > area.right() {
            spans.push(Span::styled(more, muted));
            break;
        }
        // The one shown is told by its brackets and its weight; one with
        // something unread by weight alone.
        let style = if label.current {
            theme.state(State::Focused).patch(theme.fill(Token::Raised))
        } else if label.unread == Unread::default() {
            muted
        } else {
            theme.text(Token::Body).patch(theme.weight(Modifier::BOLD))
        };
        spans.push(Span::styled(text, style));
        let rect = Rect {
            x,
            width: taken,
            ..area
        };
        if let Some(node) = nodes.get_mut(at) {
            node.bounds = rect;
        }
        hits.push((rect, label.hit));
        x += taken;
    }
    Line::from(spans).render(area, buffer);
    (hits, nodes)
}

fn cells(text: &str) -> u16 {
    width(text).0
}
