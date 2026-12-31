//! A page as panels, one for each heading, all of them shown together: what
//! belongs together is read in one look and nothing is opened to be read.
//! One panel has the keys. Where the page is taller than its tab it scrolls
//! as a whole, and the panel with the keys is always all in view.

use std::sync::Arc;

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::text::Line;
use ratatui::widgets::Widget;

use super::listing::{Details, Listing};
use super::picker::Choice;
use crate::a11y::{Node, Role};
use crate::pane::list::{fit, Item, Move, Row};
use crate::shell::frame::Frames;
use crate::tokens::{Chrome, State, Theme, Token};

/// The narrowest a panel is drawn beside another, and the widest it is drawn
/// at all: a name and its value stay one glance apart.
pub(super) const NARROWEST: u16 = 44;
pub(super) const WIDEST: u16 = 64;
/// What stands between two panels.
const PANEL_GAP: u16 = 2;
/// Separate horizontal borders so adjacent panels do not form a ladder of joints.
const ROW_GAP: u16 = 1;
/// The most panels side by side. More of them is a wall, not a page.
const ABREAST: u16 = 3;
/// A panel's heading, and the row that ends it.
const AROUND: u16 = 2;

struct Section {
    name: String,
    /// Its rows; `None` while they are lent to the page as the ones with the
    /// keys.
    listing: Option<Listing>,
}

pub(super) struct Sections {
    held: Vec<Section>,
    /// The one with the keys, also while all rows are searched.
    selected: usize,
    /// The one whose rows are lent; none while all rows are searched.
    active: Option<usize>,
    /// Every row of the page, for its search.
    all: Option<Listing>,
    notify: Arc<dyn Fn() + Send + Sync>,
    /// Where each panel is, on the whole page and not on the screen.
    panels: Vec<Rect>,
    /// The part of the screen the page is seen through.
    window: Rect,
    /// How far the page is scrolled.
    scroll: u16,
}

impl Sections {
    pub fn new(notify: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            held: Vec::new(),
            selected: 0,
            active: None,
            all: None,
            notify,
            panels: Vec::new(),
            window: Rect::default(),
            scroll: 0,
        }
    }

    /// Whether the page is shown as panels, and not as one list.
    pub const fn is_board(&self) -> bool {
        self.active.is_some()
    }

    fn store(&mut self, listing: &mut Listing) {
        let held = std::mem::replace(listing, Listing::new(Arc::clone(&self.notify)));
        match self.active {
            Some(index) => self.held[index].listing = Some(held),
            None => self.all = Some(held),
        }
    }

    fn restore(&mut self, listing: &mut Listing) {
        let held = match self.active {
            Some(index) => self.held[index].listing.take(),
            None => self.all.take(),
        };
        if let Some(held) = held {
            *listing = held;
        }
    }

    /// Take other rows. Each panel keeps its place by its heading, and the
    /// search what was typed.
    pub fn fill(&mut self, rows: Vec<Row>, choices: Vec<Vec<Choice>>, listing: &mut Listing) {
        let searching = !self.is_board() && !listing.query().text.is_empty();
        let selected = self
            .held
            .get(self.selected)
            .map(|section| section.name.clone());
        self.store(listing);
        let mut groups: Vec<(String, Vec<Row>)> = Vec::new();
        let mut name = String::new();
        for row in &rows {
            if row.heading {
                if !row.text.is_empty() {
                    name.clone_from(&row.text);
                }
                continue;
            }
            match groups.iter_mut().find(|(held, _)| *held == name) {
                Some((_, held)) => held.push(row.clone()),
                None => groups.push((name.clone(), vec![row.clone()])),
            }
        }
        let mut before = std::mem::take(&mut self.held);
        self.held = groups
            .into_iter()
            .map(|(name, rows)| {
                let mut listing = before
                    .iter_mut()
                    .find(|section| section.name == name)
                    .and_then(|section| section.listing.take())
                    .unwrap_or_else(|| Listing::new(Arc::clone(&self.notify)));
                listing.fill(rows, choices.clone());
                Section {
                    name,
                    listing: Some(listing),
                }
            })
            .collect();
        let mut all = self
            .all
            .take()
            .unwrap_or_else(|| Listing::new(Arc::clone(&self.notify)));
        all.fill(rows, choices);
        self.all = Some(all);
        self.selected = selected
            .and_then(|name| self.held.iter().position(|section| section.name == name))
            .unwrap_or(0);
        self.active = (!searching && !self.held.is_empty()).then_some(self.selected);
        self.panels.clear();
        self.restore(listing);
    }

    fn switch(&mut self, next: Option<usize>, listing: &mut Listing) {
        if self.active == next {
            return;
        }
        self.store(listing);
        self.active = next;
        if let Some(index) = next {
            self.selected = index;
        }
        self.restore(listing);
    }

    /// Lend every row of the page, to search them all.
    pub fn search(&mut self, listing: &mut Listing) {
        self.switch(None, listing);
    }

    pub fn end_search(&mut self, listing: &mut Listing) {
        if !self.held.is_empty() {
            self.switch(Some(self.selected), listing);
        }
    }

    /// Move through categories in document order, independent of their layout.
    pub fn cycle(&mut self, forward: bool, listing: &mut Listing) {
        let count = self.held.len();
        if count == 0 {
            return;
        }
        let next = if forward {
            (self.selected + 1) % count
        } else {
            (self.selected + count - 1) % count
        };
        self.switch(Some(next), listing);
    }

    /// Go to the panel beside the one with the keys. Where none stands
    /// beside it, to the next in reading order.
    pub fn sideways(&mut self, forward: bool, listing: &mut Listing) {
        let last = self.held.len().saturating_sub(1);
        let in_order = if forward {
            (self.selected + 1).min(last)
        } else {
            self.selected.saturating_sub(1)
        };
        let next = match self.panels.get(self.selected) {
            Some(from) if self.panels.iter().any(|panel| panel.x != from.x) => {
                let beside = |panel: &Rect| {
                    if forward {
                        panel.x > from.x
                    } else {
                        panel.x < from.x
                    }
                };
                self.panels
                    .iter()
                    .enumerate()
                    .filter(|(_, panel)| beside(panel))
                    .min_by_key(|(_, panel)| (panel.x.abs_diff(from.x), panel.y.abs_diff(from.y)))
                    .map_or(self.selected, |(index, _)| index)
            }
            _ => in_order,
        };
        if !self.held.is_empty() {
            self.switch(Some(next), listing);
        }
    }

    /// Go on into the panel under or over the one with the keys. Returns
    /// whether there was one.
    pub fn onward(&mut self, down: bool, listing: &mut Listing) -> bool {
        let next = match self.panels.get(self.selected) {
            Some(from) => self
                .panels
                .iter()
                .enumerate()
                .filter(|(_, panel)| {
                    panel.x == from.x
                        && if down {
                            panel.y > from.y
                        } else {
                            panel.y < from.y
                        }
                })
                .min_by_key(|(_, panel)| panel.y.abs_diff(from.y))
                .map(|(index, _)| index),
            // Nothing is drawn yet: the order of the page is its shape.
            None if down => Some(self.selected + 1).filter(|next| *next < self.held.len()),
            None => self.selected.checked_sub(1),
        };
        let Some(next) = next.filter(|_| self.is_board()) else {
            return false;
        };
        self.switch(Some(next), listing);
        listing.browse(if down { Move::First } else { Move::Last });
        true
    }

    /// Put the cursor on what `key` names, in whichever panel it is.
    pub fn focus_named(&mut self, key: &str, listing: &mut Listing) -> bool {
        let named = |name: &str| self.held.iter().position(|section| section.name == name);
        let Some(path) = key.strip_prefix("section:") else {
            return self.reveal(key, listing);
        };
        let (name, note) = match path.rsplit_once("/note:") {
            Some((name, note)) => (name, Some(note)),
            None => (path, None),
        };
        let Some(index) = named(name) else {
            return false;
        };
        self.switch(Some(index), listing);
        note.is_none_or(|note| listing.focus_named(&format!("note:{note}")))
    }

    fn reveal(&mut self, key: &str, listing: &mut Listing) -> bool {
        if listing.focus_named(key) {
            return true;
        }
        let holds = |held: &Listing| {
            held.rows()
                .iter()
                .any(|row| row.item.as_ref().is_some_and(|item| item.key() == key))
        };
        let Some(index) = self
            .held
            .iter()
            .position(|section| section.listing.as_ref().is_some_and(holds))
        else {
            return false;
        };
        self.switch(Some(index), listing);
        listing.focus_named(key)
    }

    /// The cell of the page under the cell of the screen.
    fn on_page(&self, (x, y): (u16, u16)) -> Option<Position> {
        self.window
            .contains(Position { x, y })
            .then(|| Position::new(x - self.window.x, y - self.window.y + self.scroll))
    }

    /// The cells of the screen that show `part` of the page.
    fn on_screen(&self, part: Rect) -> Rect {
        let seen = Rect::new(0, self.scroll, self.window.width, self.window.height);
        let shown = part.intersection(seen);
        if shown.is_empty() {
            return Rect::default();
        }
        Rect {
            x: shown.x + self.window.x,
            y: shown.y - self.scroll + self.window.y,
            ..shown
        }
    }

    /// The panel at the cell of the screen.
    pub fn panel_at(&self, cell: (u16, u16)) -> Option<usize> {
        let at = self.on_page(cell)?;
        self.panels.iter().position(|panel| panel.contains(at))
    }

    pub fn has_keys(&self, panel: usize) -> bool {
        self.active == Some(panel)
    }

    /// Give the panel at the cell the keys, and choose what is there.
    pub fn click(&mut self, cell: (u16, u16), listing: &mut Listing) -> Option<Item> {
        let index = self.panel_at(cell)?;
        let at = self.on_page(cell)?;
        self.switch(Some(index), listing);
        listing.click((at.x, at.y))
    }

    /// The part of `area` the panels take, in its middle.
    pub fn block(&self, area: Rect, active: &Listing) -> Rect {
        let columns = self.columns(area.width);
        let image_width = self
            .held
            .iter()
            .flat_map(|section| section.listing.as_ref().unwrap_or(active).rows())
            .filter(|row| row.raster)
            .flat_map(|row| row.text.lines())
            .map(crate::pane::list::width)
            .max()
            .unwrap_or(0);
        let widest = WIDEST.max(
            u16::try_from(image_width)
                .unwrap_or(u16::MAX)
                .saturating_add(2),
        );
        let width = (widest + PANEL_GAP)
            .saturating_mul(columns)
            .saturating_sub(PANEL_GAP)
            .min(area.width);
        Rect {
            x: area.x + (area.width - width) / 2,
            width,
            ..area
        }
    }

    fn columns(&self, width: u16) -> u16 {
        let held = u16::try_from(self.held.len()).unwrap_or(ABREAST);
        ((width + PANEL_GAP) / (NARROWEST + PANEL_GAP))
            .clamp(1, ABREAST)
            .min(held.max(1))
    }

    /// Give every panel its place on a page of `width`, each under the
    /// shortest column so far, and none taller than `tallest`.
    fn place(&mut self, width: u16, tallest: u16, active: &Listing) -> u16 {
        let columns = self.columns(width);
        let each = (width - PANEL_GAP * (columns - 1).min(width / PANEL_GAP)) / columns;
        let mut ends = vec![0_u16; usize::from(columns)];
        self.panels.clear();
        for section in &self.held {
            let listing = section.listing.as_ref().unwrap_or(active);
            let rows = listing.height(Details::OfFacts, each.saturating_sub(2));
            let height = rows.saturating_add(AROUND).min(tallest.max(AROUND));
            // The first of the shortest, so that a page reads from the left.
            let column = (0..ends.len()).min_by_key(|at| ends[*at]).unwrap_or(0);
            let x = u16::try_from(column).unwrap_or(0) * (each + PANEL_GAP);
            self.panels.push(Rect::new(x, ends[column], each, height));
            ends[column] = ends[column].saturating_add(height).saturating_add(ROW_GAP);
        }
        ends.into_iter().max().unwrap_or(0).saturating_sub(ROW_GAP)
    }

    /// Draw the panels in `area`. Returns whether some of the page is out of
    /// view.
    pub fn draw(
        &mut self,
        theme: &Theme,
        area: Rect,
        buffer: &mut Buffer,
        active: &mut Listing,
    ) -> bool {
        self.window = area.intersection(*buffer.area());
        if self.window.is_empty() {
            self.panels.clear();
            return false;
        }
        let whole = self.place(self.window.width, self.window.height, active);
        let seen = self.window.height;
        if let Some(panel) = self.panels.get(self.selected) {
            self.scroll = self
                .scroll
                .max(panel.bottom().saturating_sub(seen))
                .min(panel.y);
        }
        self.scroll = self.scroll.min(whole.saturating_sub(seen));
        // The page is drawn whole and shown through the window, so that a
        // panel the edge cuts is the same panel.
        let page = Rect::new(0, 0, self.window.width, whole.max(1));
        let mut canvas = Buffer::empty(page);
        canvas.set_style(page, theme.on(Token::Body, Token::Ground));
        let mut frames = Frames::new(page);
        for (index, section) in self.held.iter_mut().enumerate() {
            let panel = self.panels[index];
            let focused = self.active == Some(index);
            let name = if section.name.is_empty() {
                crate::words::overlay::OVERVIEW
            } else {
                section.name.as_str()
            };
            let style = if focused {
                theme.state(State::Focused)
            } else {
                theme.text(Token::Muted)
            };
            let heading = Position::new(panel.x + 1, panel.y);
            if theme.chrome() == Chrome::Pipes {
                frames.around(panel);
                if focused {
                    frames.ring(panel);
                }
                let name = fit(name, usize::from(panel.width.saturating_sub(4)), theme);
                if panel.width > 2 {
                    frames.label(heading, format!(" {name} "), style);
                }
            } else {
                let line = Rect::new(heading.x, heading.y, panel.width.saturating_sub(2), 1);
                Line::styled(format!(" {name}"), style).render(line, &mut canvas);
            }
            let body = Rect {
                x: panel.x + 1,
                y: panel.y + 1,
                width: panel.width.saturating_sub(2),
                height: panel.height.saturating_sub(AROUND),
            };
            let listing = section.listing.as_mut().unwrap_or(&mut *active);
            listing.settle();
            listing.draw(Details::OfFacts, focused, theme, body, &mut canvas);
        }
        frames.draw(theme, &mut canvas);
        for y in 0..seen.min(page.height - self.scroll) {
            for x in 0..self.window.width {
                buffer[(self.window.x + x, self.window.y + y)] =
                    canvas[(x, y + self.scroll)].clone();
            }
        }
        whole > seen
    }

    /// The panel with the keys, and how many there are.
    pub fn position(&self) -> (usize, usize) {
        (self.selected + 1, self.held.len())
    }

    /// Each panel as a list, its rows under it, wherever the page is scrolled.
    pub fn nodes(&self, active: &Listing) -> Vec<Node> {
        self.held
            .iter()
            .enumerate()
            .map(|(index, section)| {
                let focused = self.active == Some(index);
                let key = format!("section:{}", section.name);
                let mut rows = section.listing.as_ref().unwrap_or(active).nodes(focused);
                for row in &mut rows {
                    row.bounds = self.on_screen(row.bounds);
                    if row.key.starts_with("note:") {
                        row.key = format!("{key}/{}", row.key);
                    }
                }
                let name = if section.name.is_empty() {
                    crate::words::overlay::OVERVIEW
                } else {
                    section.name.as_str()
                };
                let mut node = Node::new(key, Role::List, name).with(rows);
                node.selected = Some(focused);
                node.bounds = self
                    .panels
                    .get(index)
                    .map_or(Rect::default(), |panel| self.on_screen(*panel));
                node
            })
            .collect()
    }
}
