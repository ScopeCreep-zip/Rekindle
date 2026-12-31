//! Where a tab's panes are when they need more width than the stage has: on a
//! strip as wide as they need, of which the stage shows a part. The layout is
//! the same one, placed on the strip, so neighbours, borders and dragging work
//! on it as they do on the stage. How far it is scrolled belongs to this
//! terminal alone.

use ratatui::layout::Rect;
use rekindle_workspace::layout::{Cell, PaneId};
use rekindle_workspace::workspace::Workspace;

use super::stage::{to_area, to_rect};
use crate::view::{Reveal, Viewpoint};

/// A pane narrower or lower than this cannot be read.
const NARROWEST: u16 = 22;
const LOWEST: u16 = 6;
/// The width a column has on a strip.
const COLUMN: u16 = 30;
/// How much of its neighbour shows beside a pane gone to: the only sign that
/// there is one.
const PEEK: u16 = 4;

/// The panes of a tab, in the strip's own cells. It begins where the stage
/// does, and is the stage itself when everything fits.
pub struct Strip {
    stage: Rect,
    pub area: Rect,
    /// How many cells of it are past the left edge.
    offset: u16,
    pub panes: Vec<(PaneId, Rect)>,
    /// Only the focused one of several panes is shown.
    pub alone: bool,
}

impl Strip {
    #[must_use]
    pub fn of(view: &Viewpoint, workspace: &Workspace, stage: Rect) -> Self {
        let layout = view.layout(workspace);
        let place = |area: Rect| -> Vec<(PaneId, Rect)> {
            let placed = layout.place(to_area(area)).into_iter();
            placed.map(|(pane, area)| (pane, to_rect(area))).collect()
        };
        let readable = |panes: &[(PaneId, Rect)]| {
            panes.iter().all(|(_, area)| {
                (NARROWEST..=stage.width).contains(&area.width) && area.height >= LOWEST
            })
        };
        let (mut area, mut panes) = (stage, place(stage));
        if !readable(&panes) && stage.width >= COLUMN + PEEK {
            // By their number and not their shares, so that a border that is
            // dragged does not change the width it is dragged in.
            let columns = u16::try_from(layout.columns()).unwrap_or(u16::MAX);
            area.width = columns.saturating_mul(COLUMN).max(stage.width);
            panes = place(area);
        }
        let several = panes.len() > 1;
        if several && (view.zoomed || !readable(&panes)) {
            let focused = view.focused(workspace).map(|pane| (pane.id, stage));
            return Self {
                stage,
                area: stage,
                offset: 0,
                panes: focused.into_iter().collect(),
                alone: true,
            };
        }
        let mut strip = Self {
            stage,
            area,
            offset: 0,
            panes,
            alone: false,
        };
        strip.offset = view.scrolled().min(strip.furthest());
        strip
    }

    fn furthest(&self) -> u16 {
        self.area.width - self.stage.width
    }

    /// The part of `area` that is on screen, in the screen's cells.
    #[must_use]
    pub fn on_screen(&self, area: Rect) -> Option<Rect> {
        let start = area.x.max(self.stage.x + self.offset);
        let end = area.right().min(self.stage.right() + self.offset);
        (start < end).then(|| Rect {
            x: start - self.offset,
            width: end - start,
            ..area
        })
    }

    /// The panes that are on screen from edge to edge.
    pub fn whole(&self) -> impl Iterator<Item = (PaneId, Rect)> + '_ {
        self.panes.iter().filter_map(|(pane, area)| {
            let shown = self.on_screen(*area)?;
            (shown.width == area.width).then_some((*pane, shown))
        })
    }

    /// The panes of which something is on screen, and that part.
    pub fn visible(&self) -> impl Iterator<Item = (PaneId, Rect)> + '_ {
        let shown = |(pane, area): &(PaneId, Rect)| Some((*pane, self.on_screen(*area)?));
        self.panes.iter().filter_map(shown)
    }

    /// The strip's cell at `cell` of the screen.
    #[must_use]
    pub const fn cell(&self, (x, y): Cell) -> Cell {
        (x.saturating_add(self.offset), y)
    }

    /// Whether there is more past the left and the right edge.
    #[must_use]
    pub fn more(&self) -> (bool, bool) {
        (self.offset > 0, self.offset < self.furthest())
    }

    /// The offset `step` cells on, as far as the strip goes.
    #[must_use]
    pub fn moved(&self, step: i16) -> u16 {
        self.offset.saturating_add_signed(step).min(self.furthest())
    }

    /// The offset nearest to this one that shows all of `area` and a little
    /// of what is beside it.
    fn showing(&self, area: Rect) -> u16 {
        let start = area.x - self.stage.x;
        let end = start + area.width + PEEK;
        self.offset
            .min(start.saturating_sub(PEEK))
            .max(end.saturating_sub(self.stage.width))
            .min(start)
            .min(self.furthest())
    }
}

/// Scroll to the focused pane when it was gone to, or when what is on screen
/// changed and nothing of it is left. Otherwise the strip stays where the user
/// scrolled it.
pub fn follow(view: &mut Viewpoint, workspace: &Workspace, stage: Rect) {
    let strip = Strip::of(view, workspace, stage);
    let focused = view.focused(workspace).map(|pane| pane.id);
    let held = strip.panes.iter().find(|(pane, _)| Some(*pane) == focused);
    let Some((pane, area)) = held.copied() else {
        return;
    };
    let hidden = strip.on_screen(area).is_none();
    let changed = view.followed.replace((pane, area, stage)) != Some((pane, area, stage));
    let scroll = match view.reveal {
        Reveal::Now => true,
        Reveal::OnRelease => return,
        Reveal::IfHidden => hidden,
        Reveal::No => hidden && changed,
    };
    view.reveal = Reveal::No;
    if scroll {
        view.scroll_to(strip.showing(area));
    }
}

#[cfg(test)]
#[path = "strip_tests.rs"]
mod tests;
