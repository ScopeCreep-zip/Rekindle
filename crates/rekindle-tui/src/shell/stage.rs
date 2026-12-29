//! The stage: the panes of a tab where its layout puts them, or the focused
//! one alone when it is zoomed or the terminal is too small for all of them.

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::text::Line;
use ratatui::widgets::Widget;
use rekindle_workspace::layout::Area;
use rekindle_workspace::workspace::Workspace;

use super::strip::{self, Strip};
use super::Hit;
use crate::pane::composer::Composers;
use crate::pane::conversation::Shown;
use crate::pane::timeline::say;
use crate::pane::{self, Pane};
use crate::store::Store;
use crate::text::fit;
use crate::theme::ThemeManager;
use crate::view::Viewpoint;

#[must_use]
pub const fn to_area(rect: Rect) -> Area {
    Area {
        x: rect.x,
        y: rect.y,
        width: rect.width,
        height: rect.height,
    }
}

#[must_use]
pub const fn to_rect(area: Area) -> Rect {
    Rect {
        x: area.x,
        y: area.y,
        width: area.width,
        height: area.height,
    }
}

/// What every pane is drawn from.
#[derive(Clone, Copy)]
pub struct Scene<'a> {
    pub workspace: &'a Workspace,
    pub store: &'a Store,
    pub composers: &'a Composers,
    pub theme: &'a ThemeManager,
    pub writing: bool,
}

/// Draw the stage. Returns where the cursor goes, and adds what can be
/// clicked to `hits`.
pub fn draw(
    view: &mut Viewpoint,
    scene: Scene<'_>,
    area: Rect,
    buffer: &mut Buffer,
    hits: &mut Vec<(Rect, Hit)>,
) -> Option<Position> {
    strip::follow(view, scene.workspace, area);
    let strip = Strip::of(view, scene.workspace, area);
    if strip.panes.is_empty() {
        let text = "Nothing is open here. Choose something on the left, or go to anything.";
        say(text, scene.theme, area, buffer);
        return None;
    }
    let all = view.layout(scene.workspace).tiled();
    let focused = view.focused(scene.workspace).map(|pane| pane.id);
    let has_keys = !view.sidebar_has_keys(scene.workspace);
    let mut cursor = None;
    for (id, placed) in &strip.panes {
        let id = *id;
        let (Some(open), Some(visible)) =
            (scene.workspace.session().pane(id), strip.on_screen(*placed))
        else {
            continue;
        };
        let is_focused = has_keys && focused == Some(id);
        // A pane that an edge cuts is drawn whole beside the screen, and the
        // cells that show are copied.
        let cut = visible.width < placed.width;
        let whole = if cut { *placed } else { visible };
        let mut aside = Buffer::empty(if cut { whole } else { Rect::ZERO });
        let canvas = if cut { &mut aside } else { &mut *buffer };
        let ends = [
            placed.right() == strip.area.right(),
            placed.bottom() == strip.area.bottom(),
        ];
        let inner = frame(whole, ends, is_focused, scene.theme, canvas);
        let [title, content] = head(inner);
        let name = scene
            .store
            .title(&open.target)
            .map_or_else(|| "Loading".to_owned(), |name| name.as_str().to_owned());
        let mut note = String::new();
        if strip.alone {
            let nth = all.iter().position(|pane| *pane == id).unwrap_or(0) + 1;
            let why = if view.zoomed { "ZOOMED  " } else { "" };
            note = format!("{why}{nth} of {}", all.len());
        } else if !open.kept {
            "browsing".clone_into(&mut note);
        }
        heading(&name, &note, is_focused, scene.theme, title, canvas);
        let shown = Shown {
            store: scene.store,
            composers: scene.composers,
            theme: scene.theme,
            focused: is_focused,
            writing: is_focused && scene.writing,
        };
        let state: &mut Pane = view.pane(id);
        let mut at = pane::draw(state, &open.target, shown, content, canvas);
        if cut {
            // The strip's cell that the first visible one shows.
            let from = strip.cell((visible.x, visible.y)).0;
            copy(&aside, from, visible, buffer);
            at = at.and_then(|at| {
                let x = visible.x + at.x.checked_sub(from)?;
                (x < visible.right()).then_some(Position { x, y: at.y })
            });
        }
        cursor = cursor.or(at);
        hits.push((visible, Hit::Pane(id)));
    }
    let (left, right) = strip.more();
    let style = scene.theme.style("keyword").bold();
    if left {
        buffer.set_string(area.x, area.y, "<", style);
    }
    if right {
        buffer.set_string(area.right() - 1, area.y, ">", style);
    }
    cursor
}

/// Copy what of `aside` begins in column `from` to `to` on the screen. A wide
/// character that the edge cuts in half becomes a blank.
fn copy(aside: &Buffer, from: u16, to: Rect, buffer: &mut Buffer) {
    for y in to.top()..to.bottom() {
        for (column, x) in (from..).zip(to.left()..to.right()) {
            let mut cell = aside[(column, y)].clone();
            if crate::text::width(cell.symbol()) > usize::from(to.right() - x) {
                cell.set_symbol(" ");
            }
            buffer[(x, y)] = cell;
        }
    }
}

/// Draw the borders of `whole`: its last column and its last row, unless
/// it `ends` there, as nothing comes after it. Returns what is inside.
fn frame(
    whole: Rect,
    ends: [bool; 2],
    focused: bool,
    theme: &ThemeManager,
    buffer: &mut Buffer,
) -> Rect {
    let style = if focused {
        theme.focused_border()
    } else {
        theme.unfocused_border()
    };
    let [right, below] = ends.map(|ends| u16::from(!ends));
    let inner = Rect {
        width: whole.width.saturating_sub(right),
        height: whole.height.saturating_sub(below),
        ..whole
    };
    if right == 1 {
        for y in whole.top()..whole.bottom() {
            buffer.set_string(inner.right(), y, theme.lines().vertical_right, style);
        }
    }
    if below == 1 {
        let line = theme.lines().horizontal_bottom;
        let line = line.repeat(usize::from(inner.width));
        buffer.set_string(inner.x, inner.bottom(), line, style);
    }
    inner
}

/// The title row of `area`, and what is under it.
fn head(area: Rect) -> [Rect; 2] {
    let height = area.height.min(1);
    [
        Rect { height, ..area },
        Rect {
            y: area.y + height,
            height: area.height - height,
            ..area
        },
    ]
}

fn heading(
    name: &str,
    note: &str,
    focused: bool,
    theme: &ThemeManager,
    area: Rect,
    buffer: &mut Buffer,
) {
    let cells = usize::from(area.width);
    let note = fit(note, cells / 2);
    let name = fit(name, cells.saturating_sub(crate::text::width(&note) + 3));
    let style = if focused {
        theme.style("keyword").bold().underlined()
    } else {
        theme.style("muted").underlined()
    };
    let rest = cells.saturating_sub(crate::text::width(&name) + crate::text::width(&note) + 2);
    let line = format!(" {name}{}{note} ", " ".repeat(rest));
    Line::styled(line, style).render(area, buffer);
}
