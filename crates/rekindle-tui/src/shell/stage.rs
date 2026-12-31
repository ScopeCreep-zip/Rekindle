//! The stage: the panes of a tab where its layout puts them, or the focused
//! one alone when it is zoomed or the terminal is too small for all of them.

use std::time::Duration;

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::Widget;
use rekindle_workspace::layout::{Area, PaneId};
use rekindle_workspace::session::OpenPane;
use rekindle_workspace::workspace::Workspace;

use super::frame::Frames;
use super::strip::{self, Strip};
use super::{Hit, Screen};
use crate::a11y::{Node, Role};
use crate::motion::Motions;
use crate::pane::composer::Composers;
use crate::pane::conversation::Shown;
use crate::pane::timeline::say;
use crate::pane::{self, Pane};
use crate::scroll::{thumb, Extent};
use crate::store::Store;
use crate::text::{cut, width, Cells, Keep};
use crate::tokens::{Chrome, Glyph, State, Theme, Token};
use crate::view::Viewpoint;
use crate::words::overlay::page;
use crate::words::standing;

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
    pub theme: &'a Theme,
    pub writing: bool,
}

/// Where panes are drawn while they slide to where they are.
pub struct Moving<'a> {
    pub motions: &'a mut Motions<PaneId>,
    /// The time of this frame, on the clock the slides began on.
    pub now: Duration,
}

/// Draw the stage. Returns where the cursor goes, and records on `screen`
/// what can be clicked, each pane as a node, and each link.
pub fn draw(
    view: &mut Viewpoint,
    scene: Scene<'_>,
    whole: Rect,
    buffer: &mut Buffer,
    moving: &mut Moving<'_>,
    screen: &mut Screen,
    frames: &mut Frames,
) -> Option<Position> {
    let pipes = scene.theme.chrome() == Chrome::Pipes;
    // Framed, the stage has the top and the left edge, and every pane
    // brings its right and its bottom one: a seam is drawn once.
    let area = if pipes {
        frames.row(whole.y, whole.x, whole.right());
        frames.column(whole.x, whole.y, whole.bottom());
        Rect {
            x: whole.x.saturating_add(1),
            y: whole.y.saturating_add(1),
            width: whole.width.saturating_sub(1),
            height: whole.height.saturating_sub(1),
        }
    } else {
        whole
    };
    screen.stage = area;
    strip::follow(view, scene.workspace, area);
    let strip = Strip::of(view, scene.workspace, area);
    moving.motions.settle(area, &strip.panes, moving.now);
    if strip.panes.is_empty() {
        let room = if pipes {
            frames.around(whole);
            inside(area)
        } else {
            area
        };
        say(standing::NO_PANES, scene.theme, room, buffer);
        return None;
    }
    let all = view.layout(scene.workspace).tiled();
    let focused = view.focused(scene.workspace).map(|pane| pane.id);
    let has_keys = !view.sidebar_has_keys(scene.workspace);
    let mut cursor = None;
    for (id, placed) in &strip.panes {
        let id = *id;
        // A pane on its way is drawn where it is on the way; what it is,
        // and what a key does to it, is already where it goes.
        let placed = &moving.motions.at(&id, moving.now).unwrap_or(*placed);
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
        if cut {
            aside.set_style(whole, scene.theme.on(Token::Body, Token::Ground));
        }
        let canvas = if cut { &mut aside } else { &mut *buffer };
        let ends = [
            placed.right() == strip.area.right(),
            placed.bottom() == strip.area.bottom(),
        ];
        let (title, content) = if pipes {
            (Rect::ZERO, inside(whole))
        } else {
            let [title, content] = head(frame(whole, ends, is_focused, scene.theme, canvas));
            (title, content)
        };
        let name = scene.store.title(&open.target).map_or_else(
            || crate::words::shell::LOADING.to_owned(),
            |name| name.as_str().to_owned(),
        );
        let mut note = String::new();
        if strip.alone {
            let nth = all.iter().position(|pane| *pane == id).unwrap_or(0) + 1;
            let why = if view.zoomed { standing::ZOOMED } else { "" };
            note = standing::nth_of(why, nth, all.len());
        } else if !open.kept {
            standing::BROWSING.clone_into(&mut note);
        }
        if !pipes {
            heading(&name, &note, is_focused, scene.theme, title, canvas);
        }
        let shown = Shown {
            store: scene.store,
            composers: scene.composers,
            theme: scene.theme,
            focused: is_focused,
            writing: is_focused && scene.writing,
        };
        let state: &mut Pane = view.pane(id);
        let mut at = pane::draw(state, &open.target, shown, content, canvas);
        let extent = match pane::conversation(&open.target, scene.store) {
            Some(of) => scene
                .store
                .conversation(&of)
                .map(|held| state.timeline.extent(held)),
            None => Some(state.list.extent(&pane::rows(&open.target, scene.store))),
        }
        .unwrap_or_default();
        if pipes {
            let panel = Panel {
                visible,
                ends: visible.right() == placed.right(),
                focused: is_focused,
                name: &name,
                note: &note,
                extent,
            };
            panel.frame(scene.theme, frames);
        } else if !ends[0] {
            // The seam after a pane carries the mark of where the pane is.
            let style = scene
                .theme
                .text(if is_focused { Token::Ring } else { Token::Line });
            for row in thumb(extent, content.height) {
                let y = content.y.saturating_add(row);
                canvas.set_string(content.right(), y, scene.theme.glyph(Glyph::Thumb), style);
            }
        }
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
        // A pane an edge cuts is copied cell by cell from beside the
        // screen: its links are where they were drawn there, not here.
        if !cut && pane::conversation(&open.target, scene.store).is_some() {
            screen.links.extend(state.timeline.links().iter().cloned());
        }
        screen.hits.push((visible, Hit::Pane(id)));
        screen
            .nodes
            .push(pane_node(state, open, &name, shown, visible));
    }
    // An edge with panes past it is marked.
    let (left, right) = strip.more();
    let style = scene.theme.state(State::Focused);
    let more = scene.theme.glyph(Glyph::Cut);
    if left {
        buffer.set_string(area.x, area.y, more, style);
    }
    if right {
        buffer.set_string(area.right().saturating_sub(1), area.y, more, style);
    }
    cursor
}

/// What is inside a framed panel: all of it but its last column and its
/// last row, which are its frame.
const fn inside(panel: Rect) -> Rect {
    Rect {
        width: panel.width.saturating_sub(1),
        height: panel.height.saturating_sub(1),
        ..panel
    }
}

/// A pane in a frame: what of it is on screen, and what its frame says.
struct Panel<'a> {
    visible: Rect,
    /// Its last column is on screen, so its right edge is.
    ends: bool,
    focused: bool,
    name: &'a str,
    note: &'a str,
    extent: Extent,
}

impl Panel<'_> {
    /// Mark the pane's right and bottom edges, and write in its frame: its
    /// name and where it is in the edge above it, its scroll mark in the
    /// edge to its right. The pane that has the keys is told by its
    /// frame's tone, its name's weight and a bar before its name.
    fn frame(&self, theme: &Theme, frames: &mut Frames) {
        let Self {
            visible, focused, ..
        } = *self;
        let (left, above) = (visible.x.saturating_sub(1), visible.y.saturating_sub(1));
        let (right, bottom) = (visible.right(), visible.bottom());
        if self.ends {
            frames.column(right.saturating_sub(1), above, bottom);
        }
        frames.row(bottom.saturating_sub(1), left, right);
        if focused {
            frames.ring(Rect {
                x: left,
                y: above,
                width: right.saturating_sub(left),
                height: bottom.saturating_sub(above),
            });
        }
        let style = if focused {
            theme.state(State::Focused)
        } else {
            theme.text(Token::Muted)
        };
        // A cell of line is left at each end of the edge, and one between
        // the name and what follows it.
        let room = visible.width.saturating_sub(4);
        let mark = theme.glyph(Glyph::Cut);
        let Extent {
            content,
            viewport,
            offset,
        } = self.extent;
        let place = (content > viewport)
            .then(|| page(offset.saturating_add(viewport).min(content), content));
        let after = [Some(self.note.to_owned()), place]
            .into_iter()
            .flatten()
            .filter(|said| !said.is_empty())
            .collect::<Vec<_>>()
            .join("  ");
        let after = cut(&after, Cells(room / 2), Keep::Start, mark);
        let taken = width(&after).0.saturating_add(3);
        let bar = if focused { theme.glyph(Glyph::Bar) } else { "" };
        let name = cut(
            self.name,
            Cells(room.saturating_sub(taken).saturating_sub(width(bar).0)),
            Keep::Start,
            mark,
        );
        if !name.is_empty() {
            let at = Position {
                x: visible.x.saturating_add(1),
                y: above,
            };
            frames.label(at, format!(" {bar}{name} "), style);
        }
        if !after.is_empty() {
            let x = right.saturating_sub(width(&after).0.saturating_add(4));
            frames.label(Position { x, y: above }, format!(" {after} "), style);
        }
        if self.ends {
            let tone = theme.text(if focused { Token::Ring } else { Token::Line });
            for row in thumb(self.extent, visible.height.saturating_sub(1)) {
                let at = Position {
                    x: right.saturating_sub(1),
                    y: visible.y.saturating_add(row),
                };
                frames.label(at, theme.glyph(Glyph::Thumb), tone);
            }
        }
    }
}

/// A pane as a node: its messages and its composer, or its rows.
fn pane_node(state: &Pane, open: &OpenPane, name: &str, shown: Shown<'_>, bounds: Rect) -> Node {
    let mut node = Node::new(Hit::Pane(open.id).key(), Role::Pane, name).at(bounds);
    node.actions = vec!["close-pane", "split-right", "zoom"];
    let Some(of) = pane::conversation(&open.target, shown.store) else {
        let rows = pane::rows(&open.target, shown.store);
        node.children = state.list.nodes(&rows, shown.focused);
        // A pane with nothing chosen in it has the keys itself.
        node.focused = shown.focused && !node.children.iter().any(|child| child.focused);
        return node;
    };
    node.children = state
        .timeline
        .nodes(&of, shown.store, shown.focused && !shown.writing);
    // The composer is the pane's last row and what is above it.
    let last_row = Rect {
        y: bounds.bottom().saturating_sub(1),
        height: bounds.height.min(1),
        ..bounds
    };
    let mut composer = Node::new("Composer", Role::Composer, "Message").at(last_row);
    composer.value = shown.composers.text(&of).map(|draft| draft.text.clone());
    composer.focused = shown.writing;
    composer.actions = vec!["send", "clear-draft"];
    node.children.push(composer);
    node.focused = shown.focused && !node.children.iter().any(|child| child.focused);
    node
}

/// Copy what of `aside` begins in column `from` to `to` on the screen. A wide
/// character that the edge cuts in half becomes a blank.
fn copy(aside: &Buffer, from: u16, to: Rect, buffer: &mut Buffer) {
    for y in to.top()..to.bottom() {
        for (column, x) in (from..).zip(to.left()..to.right()) {
            let mut cell = aside[(column, y)].clone();
            if width(cell.symbol()) > Cells(to.right() - x) {
                cell.set_symbol(" ");
            }
            buffer[(x, y)] = cell;
        }
    }
}

/// Draw the borders of `whole`: its last column and its last row, unless
/// it `ends` there, as nothing comes after it. Returns what is inside.
fn frame(whole: Rect, ends: [bool; 2], focused: bool, theme: &Theme, buffer: &mut Buffer) -> Rect {
    // The seam of the pane that has the keys is in the ring's tone.
    let style = theme.text(if focused { Token::Ring } else { Token::Line });
    let [right, below] = ends.map(|ends| u16::from(!ends));
    let inner = Rect {
        width: whole.width.saturating_sub(right),
        height: whole.height.saturating_sub(below),
        ..whole
    };
    if right == 1 {
        for y in whole.top()..whole.bottom() {
            buffer.set_string(inner.right(), y, theme.glyph(Glyph::Seam), style);
        }
    }
    if below == 1 {
        let line = theme.glyph(Glyph::Rule).repeat(usize::from(inner.width));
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

fn heading(name: &str, note: &str, focused: bool, theme: &Theme, area: Rect, buffer: &mut Buffer) {
    let mark = theme.glyph(Glyph::Cut);
    let note = cut(note, Cells(area.width / 2), Keep::Start, mark);
    let room = area.width.saturating_sub(width(&note).0.saturating_add(3));
    let name = cut(name, Cells(room), Keep::Start, mark);
    // Quiet chrome uses the title's weight and tone for focus; metadata
    // recedes instead of underlining the whole width of the pane.
    let style = if focused {
        theme.state(State::Focused)
    } else {
        theme.text(Token::Muted)
    };
    let taken = width(&name)
        .0
        .saturating_add(width(&note).0)
        .saturating_add(2);
    let rest = usize::from(area.width.saturating_sub(taken));
    Line::from(vec![
        Span::styled(format!(" {name}"), style),
        Span::raw(" ".repeat(rest)),
        Span::styled(format!("{note} "), theme.text(Token::Muted)),
    ])
    .render(area, buffer);
}
