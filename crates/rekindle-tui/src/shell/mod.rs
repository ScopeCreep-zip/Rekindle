//! Everything around the panes, and where each thing on screen is. Drawing
//! records what it drew, and a click is looked up in that record, the last
//! drawn first: what is on top is what gets it.

pub mod bar;
pub mod footer;
pub mod frame;
pub mod sidebar;
pub mod stage;
pub mod strip;

use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use rekindle_types::attention::Unread;
use rekindle_types::subscription_events::ConversationRef;
use rekindle_workspace::layout::{Border, Cell, PaneId};
use rekindle_workspace::session::SessionId;
use rekindle_workspace::target::TabKey;

use self::bar::Label;
use self::footer::Hint;
use self::frame::Frames;
use self::stage::{to_area, Moving, Scene};
use self::strip::Strip;
use crate::a11y::{Node, Role};
use crate::store::{Network, Store};
use crate::text::{cut, width, Cells, Keep, Safe};
use crate::tokens::{Chrome, Glyph, State, Token};
use crate::view::Viewpoint;
use crate::words::shell as words;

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
    Destination(crate::overlay::page::Page),
    DestinationContent,
    OpenTab,
    Sidebar,
    Pane(PaneId),
    /// A minimised pane.
    Dock(PaneId),
    /// Something shown over the panes.
    Overlay,
    /// The menu of keys: it takes a press and does nothing with it.
    Menu,
}

impl Hit {
    /// Identity shared by the semantic tree and rendered pointer targets.
    pub fn key(&self) -> String {
        format!("{self:?}")
    }
}

/// What the last frame drew, and where.
#[derive(Debug, Default)]
pub struct Screen {
    hits: Vec<(Rect, Hit)>,
    pub stage: Rect,
    /// Where text was being written.
    pub cursor: Option<Position>,
    /// What was drawn, as named things, in reading order.
    pub nodes: Vec<Node>,
    /// The runs of cells drawn as links, each with where it goes.
    pub links: Vec<(Rect, String)>,
}

impl Screen {
    /// Resolve a semantic owner without synthesising a pointer press.
    pub fn named(&self, key: &str) -> Option<&Hit> {
        self.hits
            .iter()
            .find(|(_, hit)| hit.key() == key)
            .map(|(_, hit)| hit)
    }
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
    pub destinations: &'a [Label],
    pub destination: Option<&'a str>,
    pub mode: &'a str,
    pub hints: &'a [Hint],
    /// Something is shown over the panels and has the keys.
    pub covered: bool,
    /// What escape does.
    pub back: Option<&'a str>,
    /// What is shown is not the session as it is now, and why.
    pub stale: Option<&'a str>,
}

/// Draw the session into `buffer`. Returns what was drawn where, and where
/// the cursor is: in a composer that is written in, else nowhere.
pub fn draw(
    whole: Rect,
    buffer: &mut Buffer,
    view: &mut Viewpoint,
    show_sidebar: bool,
    scene: Scene<'_>,
    foot: &Foot<'_>,
    mut moving: Moving<'_>,
) -> (Screen, Option<Position>) {
    let mut screen = Screen::default();
    let theme = scene.theme;
    if whole.is_empty() {
        return (screen, None);
    }
    if foot.destination.is_none() && (whole.width < SMALLEST.0 || whole.height < SMALLEST.1) {
        let shown = cut(
            words::TOO_SMALL,
            Cells(whole.width),
            Keep::Start,
            theme.glyph(Glyph::Cut),
        );
        buffer.set_string(whole.x, whole.y, shown, theme.text(Token::Body));
        return (screen, None);
    }
    let sessions = session_labels(scene);
    let docked = if foot.destination.is_some() {
        Vec::new()
    } else {
        dock_labels(view, scene)
    };
    let [top, tabs, middle, dock, last] = Layout::vertical([
        // One session draws no row for itself.
        Constraint::Length(u16::from(sessions.len() > 1)),
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(u16::from(!docked.is_empty())),
        Constraint::Length(1),
    ])
    .areas(whole);
    let mut strip = |name: &str, (hits, nodes): (Vec<(Rect, Hit)>, Vec<Node>), area: Rect| {
        screen.hits.extend(hits);
        screen
            .nodes
            .push(Node::new(name, Role::Strip, name).at(area).with(nodes));
    };
    if top.height > 0 {
        let drawn = bar::draw("", sessions, scene.theme, top, buffer);
        strip(words::SESSIONS, drawn, top);
    }
    let network = network_text(&scene.store.network, foot.stale);
    let signal = width(&network).0.saturating_add(1);
    let [tabs, signal] =
        Layout::horizontal([Constraint::Fill(1), Constraint::Length(signal)]).areas(tabs);
    let mut labels = tab_labels(view, scene);
    if foot.destination.is_some() {
        for label in &mut labels {
            label.current = false;
        }
    }
    let open = labels.pop();
    labels.extend_from_slice(foot.destinations);
    labels.extend(open);
    let drawn = bar::draw("", labels, scene.theme, tabs, buffer);
    strip(words::TABS, drawn, tabs);
    let style = theme.text(if foot.stale.is_some() {
        Token::Warning
    } else {
        Token::Muted
    });
    if !signal.is_empty() {
        buffer.set_stringn(
            signal.x,
            signal.y,
            &network,
            usize::from(signal.width),
            style,
        );
    }

    if let Some(title) = foot.destination {
        screen.stage = middle;
        screen
            .nodes
            .push(Node::new("Status", Role::Status, words::status(foot.mode, &network)).at(last));
        footer::draw(foot.mode, title, foot.hints, foot.back, theme, last, buffer);
        return (screen, None);
    }

    let in_sidebar = view.sidebar_has_keys(scene.workspace);
    let narrow = whole.width < NARROW;
    let side = match (narrow, show_sidebar || in_sidebar) {
        (true, _) if in_sidebar => middle.width,
        (false, true) => SIDEBAR,
        _ => 0,
    };
    let [side, stage] =
        Layout::horizontal([Constraint::Length(side), Constraint::Fill(1)]).areas(middle);
    let pipes = theme.chrome() == Chrome::Pipes;
    let mut frames = Frames::new(middle);
    if side.width > 0 {
        let rows = sidebar::rows(&view.tab, &view.folded, scene.store);
        let list = if pipes {
            // A panel like any other. Its right edge is the stage's left
            // one, or its own where it stands in place of the stage.
            let alone = u16::from(stage.width == 0);
            frames.row(side.y, side.x, side.right());
            frames.row(side.bottom().saturating_sub(1), side.x, side.right());
            frames.column(side.x, side.y, side.bottom());
            if alone == 1 {
                frames.column(side.right().saturating_sub(1), side.y, side.bottom());
            }
            if in_sidebar {
                frames.ring(Rect {
                    width: side.width.saturating_add(1 - alone),
                    ..side
                });
            }
            let style = if in_sidebar {
                theme.state(State::Focused)
            } else {
                theme.text(Token::Muted)
            };
            let at = Position {
                x: side.x.saturating_add(2),
                y: side.y,
            };
            frames.label(at, format!(" {} ", words::SIDEBAR), style);
            Rect {
                x: side.x.saturating_add(1),
                y: side.y.saturating_add(1),
                width: side.width.saturating_sub(1 + alone),
                height: side.height.saturating_sub(2),
            }
        } else {
            // The sidebar is told from the stage by its ground, one step
            // off, where a terminal shows that; by a seam where it cannot.
            if theme.depth().shows_fills() {
                buffer.set_style(side, theme.fill(Token::Raised));
            } else {
                let seam = side.right().saturating_sub(1);
                for y in side.top()..side.bottom() {
                    buffer.set_string(seam, y, theme.glyph(Glyph::Seam), theme.text(Token::Line));
                }
            }
            // The last column is the seam, or a margin of the lifted ground.
            Rect {
                width: side.width.saturating_sub(1),
                ..side
            }
        };
        view.sidebar()
            .draw(&rows, in_sidebar, scene.theme, list, buffer);
        screen.add(side, Hit::Sidebar);
        let rows = view.sidebar().nodes(&rows, in_sidebar);
        let sidebar = Node::new(Hit::Sidebar.key(), Role::List, words::SIDEBAR);
        screen.nodes.push(sidebar.at(side).with(rows));
    }
    screen.stage = stage;
    screen.cursor = if stage.width > 0 {
        stage::draw(
            view,
            scene,
            stage,
            buffer,
            &mut moving,
            &mut screen,
            &mut frames,
        )
    } else {
        None
    };
    // Framed, what can be done in a panel is said in its own edge, and the
    // last line says what is left. Under a dialog a panel offers nothing.
    let (of_panel, of_client): (Vec<Hint>, Vec<Hint>) = foot
        .hints
        .iter()
        .cloned()
        .partition(|hint| pipes && !foot.covered && hint.is_of_panel());
    if pipes {
        frames.actions(&of_panel, theme);
        frames.draw(theme, buffer);
    }
    if dock.height > 0 {
        let drawn = bar::draw(words::MINIMISED_LEAD, docked, scene.theme, dock, buffer);
        screen.hits.extend(drawn.0);
        let minimised = Node::new("Minimised", Role::Strip, words::MINIMISED);
        screen.nodes.push(minimised.at(dock).with(drawn.1));
    }
    // The mode and the link, said without interrupting.
    let said = words::status(foot.mode, &network);
    screen
        .nodes
        .push(Node::new("Status", Role::Status, said).at(last));
    footer::draw(
        foot.mode,
        &here(view, scene),
        &of_client,
        foot.back,
        scene.theme,
        last,
        buffer,
    );
    let cursor = screen.cursor;
    (screen, cursor)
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
        text: words::OPEN_TAB.to_owned(),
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
            let title = title.as_ref().map_or(words::LOADING, Safe::as_str);
            let of: Option<ConversationRef> = pane.target.conversation();
            Label {
                hit: Hit::Dock(pane.id),
                text: format!("{} {title}", at + 1),
                unread: of.map_or_default(|of| scene.store.unread(&of)),
                current: false,
            }
        })
        .collect()
}

#[must_use]
pub fn tab_name(tab: &TabKey, store: &Store) -> String {
    match tab {
        TabKey::Home => words::HOME_TAB.to_owned(),
        TabKey::Community(key) => store.community(key.as_str()).map_or_else(
            || words::LOADING.to_owned(),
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
    parts.join(words::PATH_BETWEEN)
}

/// The network in words: colour is never the only sign.
fn network_text(network: &Network, stale: Option<&str>) -> String {
    if let Some(why) = stale {
        return why.to_owned();
    }
    if network.paused {
        return words::PAUSED.to_owned();
    }
    if !network.attached {
        return words::OFFLINE.to_owned();
    }
    words::online(network.bars.min(5))
}
