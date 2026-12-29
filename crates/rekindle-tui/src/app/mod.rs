//! The client: events in, effects out. Keys come first, then a frame that is
//! due, then everything the Host says, one thing at a time, so that a flood
//! of messages never holds up a key.

mod act;
mod answers;
mod choose;
mod draw;
mod go;
mod news;
mod reading;
mod writing;

use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::Arc;
use std::time::Duration;

use crossterm::event::{
    Event as Input, KeyEvent, KeyEventKind, MouseButton, MouseEvent, MouseEventKind,
};
use futures_util::{Stream, StreamExt};
use rekindle_client::attach::{Attached, Connector, State};
use rekindle_client::DaemonClient;
use rekindle_ipc::protocol::{IpcRequest, SessionEntry};
use rekindle_types::config::user::TuiSection;
use rekindle_types::read_position::MessageRef;
use rekindle_types::subscription_events::ConversationRef;
use rekindle_workspace::layout::{Border, Layout, PaneId};
use rekindle_workspace::session::SessionId;
use rekindle_workspace::workspace::{Change, Workspace};
use tokio::sync::Notify;
use tokio::time::Instant;

use crate::frames::Frames;
use crate::input::action::{Action, Place as At, Snapshot};
use crate::input::key::{pressed, Key};
use crate::input::keymap::{Keymap, Table};
use crate::input::mode::{Back, Focus, Mode, Pressed};
use crate::input::paste::{Burst, Input as Typed};
use crate::jobs::{After, Jobs};
use crate::login::Login;
use crate::overlay::review::Review;
use crate::overlay::toast::{Level, Toasts};
use crate::overlay::Over;
use crate::pane::composer::Composers;
use crate::pane::{conversation, standing, Standing};
use crate::shell::Screen;
use crate::store::fetch::Need;
use crate::store::Store;
use crate::terminal::Display;
use crate::theme::ThemeManager;
use crate::view::{Jumps, Place, Reveal, Viewpoint};

/// How far a turn of the wheel sideways slides the panes, in cells.
const SLIDE: i16 = 6;

/// How long copied text stays in the clipboard.
const CLIPBOARD: Duration = Duration::from_secs(30);

/// What the user is told when a review of theirs is cancelled while a message
/// was being sent.
const NOT_SENT: &str = "Not sent";

pub struct App {
    config: TuiSection,
    attached: Attached,
    jobs: Jobs,
    store: Store,
    composers: Composers,
    login: Login,
    /// The SSH agent may still open the identity this client starts with.
    ask_agent: bool,
    /// Where this terminal is in each session it showed.
    views: HashMap<SessionId, Viewpoint>,
    jumps: Jumps,
    /// Where a jump began that ends when the Host opened its pane.
    leaving: Option<Place>,
    /// The sessions there are, by id alone, for when ours is deleted.
    others: Vec<SessionId>,
    focus: Focus<Over>,
    keymap: Keymap,
    theme: ThemeManager,
    toasts: Toasts,
    show_sidebar: bool,
    /// The last picker closed, to open again as it was.
    last_picker: Option<Over>,
    menu_page: usize,

    frames: Frames,
    /// Something that works beside us has more to show.
    more: Arc<Notify>,
    screen: Screen,
    dragging: Option<Border>,
    enhanced_keyboard: bool,
    marks_pastes: bool,
    burst: Burst,
    /// The terminal has the focus, so what is on screen is being read.
    watched: bool,

    /// Messages that were on screen and are not reported yet.
    read: HashMap<ConversationRef, Vec<MessageRef>>,
    /// What was reported last, so that it is reported once.
    reported: HashMap<ConversationRef, Vec<MessageRef>>,
    read_due: Option<Instant>,
    /// Marked unread by the user: left alone until another pane is chosen.
    left_unread: Option<ConversationRef>,
    /// Where the Host was last told that we type.
    typing: Option<ConversationRef>,
    /// Withdrawn joins that were told already.
    withdrawn: HashSet<String>,

    clipboard: Option<arboard::Clipboard>,
    clear_clipboard: Option<Instant>,
    /// The next frame begins from an empty screen.
    redraw: bool,
    quit: bool,
}

impl App {
    #[must_use]
    pub fn new(
        config: TuiSection,
        session: Option<SessionId>,
        connect: Connector,
        theme: ThemeManager,
    ) -> Self {
        let (keymap, errors) = Keymap::load(config.keymap, &config.keys);
        let mut toasts = Toasts::default();
        for error in errors {
            toasts.say(Level::Warning, &error.to_string(), Instant::now());
        }
        Self {
            attached: Attached::new(session, connect),
            jobs: Jobs::default(),
            store: Store::default(),
            composers: Composers::default(),
            login: Login::default(),
            ask_agent: true,
            views: HashMap::new(),
            jumps: Jumps::default(),
            leaving: None,
            others: Vec::new(),
            focus: Focus::new(Mode::from(keymap.start)),
            keymap,
            theme,
            toasts,
            show_sidebar: true,
            last_picker: None,
            menu_page: 0,
            frames: Frames::new(config.frame_rate),
            more: Arc::new(Notify::new()),
            screen: Screen::default(),
            dragging: None,
            enhanced_keyboard: false,
            marks_pastes: true,
            burst: Burst::default(),
            watched: true,
            read: HashMap::new(),
            reported: HashMap::new(),
            read_due: None,
            left_unread: None,
            typing: None,
            withdrawn: HashSet::new(),
            clipboard: None,
            clear_clipboard: None,
            redraw: false,
            quit: false,
            config,
        }
    }

    /// Run on `terminal`, taking what is typed from `input`, until the user
    /// leaves or everything on this device was deleted.
    ///
    /// # Errors
    /// The terminal is gone.
    pub async fn run(
        &mut self,
        terminal: &mut impl Display,
        mut input: impl Stream<Item = io::Result<Input>> + Unpin,
    ) -> anyhow::Result<()> {
        self.enhanced_keyboard = terminal.enhanced_keyboard();
        self.marks_pastes = terminal.marks_pastes();
        terminal.title("Rekindle");
        let more = Arc::clone(&self.more);
        self.frames.soon();
        while !self.quit {
            tokio::select! {
                biased;
                event = input.next() => match event {
                    Some(event) => self.input(event?),
                    None => break,
                },
                () = until(self.burst.due()) => {
                    for typed in self.burst.release(Instant::now()) {
                        self.typed(typed);
                    }
                }
                () = self.frames.due() => {
                    let mode = self.focus.mode();
                    if std::mem::take(&mut self.redraw) {
                        terminal.redraw()?;
                    }
                    terminal.draw(mode, |frame| self.draw(frame))?;
                }
                done = self.jobs.next() => self.done(done),
                update = self.attached.next() => self.update(update),
                () = more.notified() => self.frames.soon(),
                () = until(self.read_due) => self.report_read(),
                () = until(self.clear_clipboard) => self.empty_clipboard(),
            }
        }
        self.empty_clipboard();
        Ok(())
    }

    fn input(&mut self, event: Input) {
        self.frames.soon();
        match event {
            Input::Key(key) if key.kind == KeyEventKind::Release => {}
            Input::Key(key) if self.marks_pastes => self.key(key),
            Input::Key(key) => {
                for typed in self.burst.press(key, Instant::now()) {
                    self.typed(typed);
                }
            }
            Input::Paste(text) => self.paste(&text),
            Input::Mouse(mouse) => self.mouse(mouse),
            Input::FocusGained => self.watched = true,
            Input::FocusLost => self.watched = false,
            Input::Resize(..) => {}
        }
    }

    fn typed(&mut self, typed: Typed) {
        self.frames.soon();
        match typed {
            Typed::Key(key) => self.key(key),
            Typed::Paste(text) => self.paste(&text),
        }
    }

    /// A paste is text, whatever the mode: none of it runs as keys.
    fn paste(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        if self.is_locked() {
            self.login.insert(&text);
        } else if let Some(over) = self.focus.top() {
            over.insert(&text);
        } else if self.snapshot().writable {
            self.focus.enter(Mode::Insert);
            self.write(&text);
        }
    }

    fn is_locked(&self) -> bool {
        matches!(self.attached.attachment().state(), State::Locked)
    }

    fn key(&mut self, event: KeyEvent) {
        let Some(key) = pressed(event) else {
            return;
        };
        if self.is_locked() {
            if Key::parse("ctrl-c") == Some(key) {
                self.quit = true;
            } else if let (Some(unlock), Some(client)) =
                (self.login.key(event), self.attached.link())
            {
                self.jobs.ask(client, unlock, After::Unlock);
            }
            return;
        }
        if self.focus.chord().is_some() && Key::parse("pagedown") == Some(key) {
            self.menu_page += 1;
            return;
        }
        self.menu_page = 0;
        if let Some((_, view)) = self.here() {
            // A pane just gone to is still to be shown whole.
            if view.reveal == Reveal::No {
                view.reveal = Reveal::IfHidden;
            }
        }
        let state = self.snapshot();
        let nothing_open = self.focus.back(&state).is_none();
        match self.focus.press(key, &self.keymap, &state, Instant::now()) {
            Pressed::Run(action) => self.act(action),
            Pressed::Went(back) => self.went(back),
            Pressed::Pending => {
                if key == Key::ESC && nothing_open {
                    self.toasts.dismiss();
                }
                if let Some(chord) = self.focus.chord() {
                    self.frames.at(chord.shown_from());
                }
            }
            Pressed::Unbound(key) => self.text(key),
        }
    }

    /// A key that runs nothing is text where text is taken.
    fn text(&mut self, key: Key) {
        let Some(typed) = key.text() else {
            return;
        };
        let label = match self.focus.top() {
            Some(Over::Labels(labels)) => labels.pane(typed),
            Some(over) => {
                over.insert(typed.encode_utf8(&mut [0; 4]));
                return;
            }
            None => {
                if self.focus.mode() == Mode::Insert {
                    self.write(typed.encode_utf8(&mut [0; 4]));
                }
                return;
            }
        };
        if let Some(pane) = label {
            self.focus.close();
            self.go_to_pane(pane);
        }
    }

    /// Escape went back one level; the pane does its part of it.
    fn went(&mut self, back: Back) {
        match back {
            Back::CloseLayer => match self.focus.take_left() {
                Some(Over::Review(review)) => self.cancel_review(*review),
                Some(picker @ Over::Picker(_)) => self.last_picker = Some(picker),
                Some(Over::Prompt(_) | Over::Labels(_)) | None => {}
            },
            Back::EndSelection => self.select(false),
            Back::CancelReply => {
                if let Some(of) = self.conversation() {
                    let wanted = self.composers.cancel(&of);
                    self.want(wanted);
                }
            }
            Back::EndSearch => self.on_timeline(|timeline, _| timeline.search(None)),
            Back::LeaveInsert | Back::LeaveWindow => {}
        }
    }

    fn mouse(&mut self, mouse: MouseEvent) {
        let cell = (mouse.column, mouse.row);
        match mouse.kind {
            MouseEventKind::ScrollDown => self.scroll(cell, Action::Next),
            MouseEventKind::ScrollUp => self.scroll(cell, Action::Previous),
            MouseEventKind::Down(MouseButton::Left) => self.click(cell),
            MouseEventKind::Drag(MouseButton::Left) => {}
            MouseEventKind::ScrollLeft => self.slide(-SLIDE),
            MouseEventKind::ScrollRight => self.slide(SLIDE),
            MouseEventKind::Up(MouseButton::Left) => self.release(cell),
            _ => {}
        }
    }

    // ── What is shown ────────────────────────────────────────────────

    fn workspace(&self) -> Option<&Workspace> {
        Some(self.attached.attachment().shown()?.0)
    }

    /// The session, and where this terminal is in it.
    fn here(&mut self) -> Option<(&Workspace, &mut Viewpoint)> {
        let (workspace, _) = self.attached.attachment().shown()?;
        let id = workspace.session().id().clone();
        Some((workspace, self.views.entry(id).or_default()))
    }

    fn view(&self) -> Option<&Viewpoint> {
        self.views.get(self.workspace()?.session().id())
    }

    fn focused(&self) -> Option<&rekindle_workspace::session::OpenPane> {
        self.view()?.focused(self.workspace()?)
    }

    /// The conversation of the focused pane.
    fn conversation(&self) -> Option<ConversationRef> {
        if self.at_sidebar() {
            return None;
        }
        crate::pane::conversation(&self.focused()?.target, &self.store)
    }

    fn at_sidebar(&self) -> bool {
        self.workspace()
            .zip(self.view())
            .is_some_and(|(workspace, view)| view.sidebar_has_keys(workspace))
    }

    /// The Host, or `None` after saying why it cannot be asked now.
    fn host(&mut self) -> Option<Arc<DaemonClient>> {
        match self.attached.host() {
            Ok(client) => Some(Arc::clone(client)),
            Err(blocked) => {
                self.say(Level::Warning, &blocked.to_string());
                None
            }
        }
    }

    fn ask(&mut self, request: IpcRequest, after: After) {
        if let Some(client) = self.host() {
            self.jobs.ask(&client, request, after);
        }
    }

    fn change(&mut self, change: Change) {
        if let Err(blocked) = self.attached.change(change) {
            self.say(Level::Warning, &blocked.to_string());
        }
    }

    fn need(&mut self, needs: Vec<Need>) {
        // What is not asked for now is asked for once the session is live.
        if let Ok(client) = self.attached.host() {
            let client = Arc::clone(client);
            for need in needs {
                self.jobs.fetch(&client, need);
            }
        }
    }

    fn say(&mut self, level: Level, text: &str) {
        self.toasts.say(level, text, Instant::now());
        self.frames.soon();
    }

    /// What can be done now, as plain facts.
    fn snapshot(&self) -> Snapshot {
        let live = self.attached.attachment().changeable().is_ok();
        let mut state = Snapshot {
            live,
            enhanced_keyboard: self.enhanced_keyboard,
            arranging: self.focus.mode() == Mode::Window,
            sessions: self.live_sessions().count(),
            in_voice: self.store.in_voice.is_some(),
            can_go_back: self
                .jumps
                .find(false, |place| self.is_there(place))
                .is_some(),
            can_go_forward: self
                .jumps
                .find(true, |place| self.is_there(place))
                .is_some(),
            ..Snapshot::default()
        };
        let (Some(workspace), Some(view)) = (self.workspace(), self.view()) else {
            return state;
        };
        let layout = view.layout(workspace);
        state.zoomed = view.zoomed;
        state.tiled = layout.tiled().len();
        state.minimised = layout.minimised().len();
        state.community = view.tab != rekindle_workspace::target::TabKey::Home;
        state.can_reopen = workspace.session().can_reopen();
        if view.sidebar_has_keys(workspace) {
            state.place = At::Sidebar;
            return state;
        }
        let Some(pane) = view.focused(workspace) else {
            return state;
        };
        state.reused = !pane.kept;
        state.voice_room = matches!(
            pane.target,
            rekindle_workspace::target::Target::Voice { .. }
        );
        state.gone = matches!(standing(&pane.target, &self.store), Standing::Gone(_));
        state.place = At::List;
        let Some(of) = pane.target.conversation() else {
            return state;
        };
        state.writable = !state.gone && conversation::refusal(&of, &self.store).is_none();
        if crate::pane::is_forum(&of, &self.store) {
            return state;
        }
        state.place = At::Timeline;
        state.in_thread = matches!(of, ConversationRef::Thread { .. });
        state.composer_empty = self.composers.is_empty(&of);
        state.replying = self.composers.is_replying(&of);
        if let Some(held) = view.peek(pane.id) {
            state.searching = held.timeline.is_searching();
            state.selected = conversation::selected(&held.timeline, &of, &self.store);
        }
        state
    }

    /// The table the keys are looked up in now.
    fn table(&self) -> Table {
        self.focus.table()
    }

    fn live_sessions(&self) -> impl Iterator<Item = &SessionEntry> {
        self.store
            .sessions
            .iter()
            .filter(|session| !session.deleted)
    }

    fn layout(&self) -> Layout {
        self.workspace()
            .zip(self.view())
            .map(|(workspace, view)| view.layout(workspace))
            .unwrap_or_default()
    }

    fn copy(&mut self, text: &str) {
        let copied = match &mut self.clipboard {
            Some(clipboard) => clipboard.set_text(text),
            None => arboard::Clipboard::new().and_then(|mut clipboard| {
                let copied = clipboard.set_text(text);
                self.clipboard = Some(clipboard);
                copied
            }),
        };
        match copied {
            Ok(()) => {
                self.clear_clipboard = Some(Instant::now() + CLIPBOARD);
                self.say(
                    Level::Done,
                    "Copied. The clipboard is emptied in 30 seconds",
                );
            }
            Err(error) => self.say(Level::Warning, &format!("Not copied: {error}")),
        }
    }

    fn empty_clipboard(&mut self) {
        if self.clear_clipboard.take().is_some() {
            if let Some(clipboard) = &mut self.clipboard {
                // Another program may hold it by now.
                let _ = clipboard.clear();
            }
        }
    }

    /// The panes of the tab, in reading order.
    fn tiled(&self) -> Vec<PaneId> {
        self.layout().tiled()
    }

    /// Show a review over everything.
    fn review(&mut self, review: rekindle_types::intent::IntentReview, after: Option<After>) {
        self.focus
            .open(Over::Review(Box::new(Review::new(review, after))));
    }
}

async fn until(when: Option<Instant>) {
    match when {
        Some(when) => tokio::time::sleep_until(when).await,
        None => std::future::pending().await,
    }
}

// The bus and the client's key are found through the environment, which only
// Unix lets a test point elsewhere.
#[cfg(all(test, unix))]
#[path = "driver_tests.rs"]
mod tests;
