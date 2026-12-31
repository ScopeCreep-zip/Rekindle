//! Pack sections intact; repeat the heading when a section exceeds a column.

use super::Entry;
use crate::a11y::{Node, Role};
use crate::input::action::Group;
use crate::pane::list::{fit, width};
use crate::tokens::{Theme, Token};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Widget;

pub(super) enum Row<'a> {
    Heading(Group),
    Action(&'a Entry),
    Gap,
}

impl Row<'_> {
    fn line(&self, keys: usize, cells: usize, theme: &Theme) -> Line<'static> {
        match self {
            Self::Gap => Line::default(),
            Self::Heading(group) => Line::styled(
                fit(&group.label().to_uppercase(), cells, theme),
                theme.text(Token::Muted),
            ),
            Self::Action(entry) => {
                let pad = " ".repeat(keys.saturating_sub(width(&entry.keys)) + 2);
                let label = match entry.refused {
                    Some(why) => format!("{}  {why}", entry.label),
                    None => entry.label.clone(),
                };
                let label = fit(&label, cells.saturating_sub(keys + 2), theme);
                let (key_style, label_style) = if entry.refused.is_some() {
                    (theme.text(Token::Faint), theme.text(Token::Faint))
                } else {
                    (theme.text(Token::Accent), theme.text(Token::Body))
                };
                Line::from(vec![
                    Span::styled(format!("{}{pad}", entry.keys), key_style),
                    Span::styled(label, label_style),
                ])
            }
        }
    }
}

pub(super) fn draw(
    columns: &[Vec<Row<'_>>],
    count: usize,
    keys: usize,
    theme: &Theme,
    inside: Rect,
    buffer: &mut Buffer,
) -> Vec<Node> {
    let mut nodes = Vec::new();
    let cells = usize::from(inside.width) / count;
    for (column, lines) in columns.iter().take(count).enumerate() {
        for (at, row) in lines.iter().take(usize::from(inside.height)).enumerate() {
            let (Ok(x), Ok(y)) = (u16::try_from(column * cells), u16::try_from(at)) else {
                continue;
            };
            let place = Rect {
                x: inside.x + x,
                y: inside.y + y,
                width: u16::try_from(cells).unwrap_or(inside.width),
                height: 1,
            };
            row.line(keys, cells.saturating_sub(2), theme)
                .render(place, buffer);
            let node = match row {
                Row::Gap => continue,
                Row::Heading(group) => {
                    Node::new(format!("group-{column}-{at}"), Role::Heading, group.label())
                }
                Row::Action(entry) => {
                    let mut node = Node::new(&entry.keys, Role::Item, &entry.label);
                    node.value = Some(match entry.refused {
                        Some(why) => format!("{}: {why}", entry.keys),
                        None => entry.keys.clone(),
                    });
                    node
                }
            };
            nodes.push(node.at(place));
        }
    }
    nodes
}

pub(super) fn columns(entries: &[Entry], rows: usize) -> Vec<Vec<Row<'_>>> {
    let mut columns = Vec::new();
    let mut column = Vec::new();
    for group in Group::ALL {
        let section: Vec<_> = entries
            .iter()
            .filter(|entry| entry.group == group)
            .collect();
        for part in section.chunks(rows.saturating_sub(1).max(1)) {
            let needed = part.len() + 1 + usize::from(!column.is_empty());
            if column.len() + needed > rows && !column.is_empty() {
                columns.push(std::mem::take(&mut column));
            }
            if !column.is_empty() {
                column.push(Row::Gap);
            }
            column.push(Row::Heading(group));
            column.extend(part.iter().map(|entry| Row::Action(entry)));
        }
    }
    if !column.is_empty() {
        columns.push(column);
    }
    columns
}
