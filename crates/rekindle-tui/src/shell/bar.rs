//! One row of things to go to: the sessions, the tabs, and the minimised
//! panes.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Widget;
use rekindle_types::attention::Unread;

use super::Hit;
use crate::pane::list::badge;
use crate::text::{fit, width};
use crate::theme::ThemeManager;

/// The longest name before it is cut.
const LONGEST: usize = 24;

pub struct Label {
    pub hit: Hit,
    pub text: String,
    pub unread: Unread,
    /// It is the one shown.
    pub current: bool,
}

/// Draw `labels` in `area`, the current one always among them. Returns where
/// each can be clicked.
pub fn draw(
    lead: &str,
    labels: Vec<Label>,
    theme: &ThemeManager,
    area: Rect,
    buffer: &mut Buffer,
) -> Vec<(Rect, Hit)> {
    let muted = theme.style("muted");
    let texts: Vec<String> = labels
        .iter()
        .map(|label| {
            let name = fit(&label.text, LONGEST);
            let count = badge(label.unread);
            let text = if count.is_empty() {
                name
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
    let room = usize::from(area.width).saturating_sub(width(lead) + 2);
    let current = labels.iter().position(|label| label.current).unwrap_or(0);
    // Labels leave on the left until the current one fits.
    let first = (0..=current)
        .find(|first| {
            texts
                .get(*first..=current)
                .is_none_or(|shown| shown.iter().map(|text| width(text)).sum::<usize>() <= room)
        })
        .unwrap_or(current);
    let mut spans = vec![Span::styled(lead.to_owned(), muted)];
    let mut x = area.x.saturating_add(cells(lead));
    if first > 0 {
        spans.push(Span::styled("<", muted));
        x = x.saturating_add(1);
    }
    let mut hits = Vec::new();
    for (label, text) in labels.into_iter().zip(texts).skip(first) {
        let taken = cells(&text);
        if x.saturating_add(taken) > area.right() {
            spans.push(Span::styled(">", muted));
            break;
        }
        let style = if label.current {
            theme.style("keyword").bold()
        } else if label.unread == Unread::default() {
            muted
        } else {
            ratatui::style::Style::new()
                .fg(theme.color("text.primary"))
                .bold()
        };
        spans.push(Span::styled(text, style));
        let rect = Rect {
            x,
            width: taken,
            ..area
        };
        hits.push((rect, label.hit));
        x += taken;
    }
    Line::from(spans).render(area, buffer);
    hits
}

fn cells(text: &str) -> u16 {
    u16::try_from(width(text)).unwrap_or(u16::MAX)
}
