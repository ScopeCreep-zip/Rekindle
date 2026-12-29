//! Everything around the panes, and where each thing on screen is. Drawing
//! records what it drew, and a click is looked up in that record, the last
//! drawn first: what is on top is what gets it.

pub mod bar;
pub mod footer;
pub mod sidebar;
pub mod stage;
pub mod strip;

use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::text::Line;
use ratatui::Frame;
use rekindle_types::attention::Unread;
use rekindle_types::subscription_events::ConversationRef;
use rekindle_workspace::layout::{Border, Cell, PaneId};
use rekindle_workspace::session::SessionId;
use rekindle_workspace::target::TabKey;

use self::bar::Label;
use self::footer::Hint;
use self::stage::{to_area, Scene};
use self::strip::Strip;
use crate::store::{Network, Store};
use crate::text::{fit, Safe};
use crate::view::Viewpoint;

/// The smallest terminal anything is drawn on.
const SMALLEST: (u16, u16) = (40, 10);
const SIDEBAR: u16 = 22;
/// A terminal this narrow shows the sidebar in place of the stage.
const NARROW: u16 = 60;

/// Something on screen that can be clicked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hit {
    Session(SessionId),
    Tab(TabKey),
    OpenTab,
    Sidebar,
    Pane(PaneId),
    /// A minimised pane.
    Dock(PaneId),
    /// Something shown over the panes.
    Overlay,
}

/// What the last frame drew, and where.
#[derive(Debug, Default)]
pub struct Screen {
    hits: Vec<(Rect, Hit)>,
    pub stage: Rect,
    /// Where text was being written.
    pub cursor: Option<Position>,
}

impl Screen {
    pub fn add(&mut self, area: Rect, hit: Hit) {
        self.hits.push((area, hit));
    }

    /// What is on top at `cell`.
    #[must_use]
    pub fn hit(&self, (x, y): Cell) -> Option<&Hit> {
        self.hits
            .iter()
            .rev()
            .find(|(area, _)| area.contains(Position { x, y }))
            .map(|(_, hit)| hit)
    }

    /// The border at `cell`, when nothing is over it and every pane is shown.
    #[must_use]
    pub fn border(&self, cell: Cell, view: &Viewpoint, scene: Scene<'_>) -> Option<Border> {
        let strip = Strip::of(view, scene.workspace, self.stage);
        if strip.alone || !matches!(self.hit(cell), Some(Hit::Pane(_))) {
            return None;
        }
        view.layout(scene.workspace)
            .border_at(to_area(strip.area), strip.cell(cell))
    }
}

/// What the last line says.
pub struct Foot<'a> {
    pub mode: &'a str,
    pub hints: &'a [Hint],
    /// What escape does.
    pub back: Option<&'a str>,
    /// What is shown is not the session as it is now, and why.
    pub stale: Option<&'a str>,
}

/// Draw the session. The cursor is placed in a composer that is written in.
pub fn draw(
    frame: &mut Frame<'_>,
    view: &mut Viewpoint,
    show_sidebar: bool,
    scene: Scene<'_>,
    foot: &Foot<'_>,
) -> Screen {
    let mut screen = Screen::default();
    let whole = frame.area();
    if whole.width < SMALLEST.0 || whole.height < SMALLEST.1 {
        let text = "Rekindle needs more room.";
        frame.render_widget(Line::raw(fit(text, usize::from(whole.width))), whole);
        return screen;
    }
    let sessions = session_labels(scene);
    let docked = dock_labels(view, scene);
    let [top, tabs, middle, dock, last] = Layout::vertical([
        // One session draws no row for itself.
        Constraint::Length(u16::from(sessions.len() > 1)),
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(u16::from(!docked.is_empty())),
        Constraint::Length(1),
    ])
    .areas(whole);
    let buffer = frame.buffer_mut();
    if top.height > 0 {
        screen
            .hits
            .extend(bar::draw("", sessions, scene.theme, top, buffer));
    }
    let network = network_text(&scene.store.network, foot.stale);
    let signal = u16::try_from(crate::text::width(&network) + 1).unwrap_or(tabs.width);
    let [tabs, signal] =
        Layout::horizontal([Constraint::Fill(1), Constraint::Length(signal)]).areas(tabs);
    screen.hits.extend(bar::draw(
        "",
        tab_labels(view, scene),
        scene.theme,
        tabs,
        buffer,
    ));
    let style = if foot.stale.is_some() {
        scene.theme.style("warning_style")
    } else {
        scene.theme.style("muted")
    };
    buffer.set_string(signal.x, signal.y, &network, style);

    let in_sidebar = view.sidebar_has_keys(scene.workspace);
    let narrow = whole.width < NARROW;
    let side = match (narrow, show_sidebar || in_sidebar) {
        (true, _) if in_sidebar => middle.width,
        (false, true) => SIDEBAR,
        _ => 0,
    };
    let [side, stage] =
        Layout::horizontal([Constraint::Length(side), Constraint::Fill(1)]).areas(middle);
    if side.width > 0 {
        let rows = sidebar::rows(&view.tab, &view.folded, scene.store);
        let line = Rect {
            x: side.right() - 1,
            width: 1,
            ..side
        };
        for y in line.top()..line.bottom() {
            let border = scene.theme.lines().vertical_right;
            buffer.set_string(line.x, y, border, scene.theme.unfocused_border());
        }
        let list = Rect {
            width: side.width - 1,
            ..side
        };
        view.sidebar()
            .draw(&rows, in_sidebar, scene.theme, list, buffer);
        screen.add(side, Hit::Sidebar);
    }
    screen.stage = stage;
    screen.cursor = if stage.width > 0 {
        stage::draw(view, scene, stage, buffer, &mut screen.hits)
    } else {
        None
    };
    if dock.height > 0 {
        let hits = bar::draw(" minimised: ", docked, scene.theme, dock, buffer);
        screen.hits.extend(hits);
    }
    footer::draw(
        foot.mode,
        &here(view, scene),
        foot.hints,
        foot.back,
        scene.theme,
        last,
        buffer,
    );
    if let Some(cursor) = screen.cursor {
        frame.set_cursor_position(cursor);
    }
    screen
}

fn session_labels(scene: Scene<'_>) -> Vec<Label> {
    let shown = scene.workspace.session().id();
    scene
        .store
        .sessions
        .iter()
        .filter(|session| !session.deleted)
        .enumerate()
        .map(|(at, session)| Label {
            hit: Hit::Session(session.id.clone()),
            text: format!("{} {}", at + 1, session.name.as_str()),
            unread: session.shows.iter().map(|of| scene.store.unread(of)).sum(),
            current: session.id == *shown,
        })
        .collect()
}

fn tab_labels(view: &Viewpoint, scene: Scene<'_>) -> Vec<Label> {
    let mut labels: Vec<Label> = scene
        .workspace
        .session()
        .tabs()
        .map(|tab| Label {
            text: tab_name(&tab, scene.store),
            unread: scene.store.unread_in(&tab),
            current: tab == view.tab,
            hit: Hit::Tab(tab),
        })
        .collect();
    labels.push(Label {
        hit: Hit::OpenTab,
        text: "+".to_owned(),
        unread: Unread::default(),
        current: false,
    });
    labels
}

fn dock_labels(view: &Viewpoint, scene: Scene<'_>) -> Vec<Label> {
    view.layout(scene.workspace)
        .minimised()
        .iter()
        .filter_map(|pane| scene.workspace.session().pane(*pane))
        .enumerate()
        .map(|(at, pane)| {
            let title = scene.store.title(&pane.target);
            let title = title.as_ref().map_or("Loading", Safe::as_str);
            let of: Option<ConversationRef> = pane.target.conversation();
            Label {
                hit: Hit::Dock(pane.id),
                text: format!("{} {title}", at + 1),
                unread: of.map(|of| scene.store.unread(&of)).unwrap_or_default(),
                current: false,
            }
        })
        .collect()
}

#[must_use]
pub fn tab_name(tab: &TabKey, store: &Store) -> String {
    match tab {
        TabKey::Home => "DMs".to_owned(),
        TabKey::Community(key) => store.community(key.as_str()).map_or_else(
            || "Loading".to_owned(),
            |community| Safe::line(&community.view.name).as_str().to_owned(),
        ),
    }
}

/// Session, tab and pane.
fn here(view: &Viewpoint, scene: Scene<'_>) -> String {
    let session = scene.workspace.session();
    let mut parts = vec![
        session.name().as_str().to_owned(),
        tab_name(&view.tab, scene.store),
    ];
    let title = view
        .focused(scene.workspace)
        .and_then(|pane| scene.store.title(&pane.target));
    parts.extend(title.map(|title| title.as_str().to_owned()));
    parts.join(" > ")
}

/// The network in words: colour is never the only sign.
fn network_text(network: &Network, stale: Option<&str>) -> String {
    if let Some(why) = stale {
        return why.to_owned();
    }
    if network.paused {
        return "network paused".to_owned();
    }
    if !network.attached {
        return "offline".to_owned();
    }
    format!("online {}/5", network.bars.min(5))
}
