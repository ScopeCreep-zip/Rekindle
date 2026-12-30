//! The client: events in, effects out. Keys come first, then a frame that is
//! due, then everything the Host says, one thing at a time, so that a flood
//! of messages never holds up a key.

mod act;
mod answers;
mod attention;
mod choose;
mod draw;
mod go;
mod keys;
mod links;
mod messages;
mod news;
mod reading;
mod themes;
mod writing;

use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::Arc;
use std::time::Duration;

use crossterm::event::Event as Input;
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
use tokio::sync::{oneshot, Notify};
use tokio::time::Instant;

use crate::a11y::door::{Answer, Published};

use crate::frames::Frames;
use crate::input::action::{Place as At, Snapshot};
use crate::input::keymap::{Keymap, Table};
use crate::input::mode::{Focus, Mode};
use crate::input::paste::Burst;
use crate::jobs::{After, Jobs};
use crate::login::Login;
use crate::motion::Motions;
use crate::overlay::review::Review;
use crate::overlay::toast::{Level, Toasts};
use crate::overlay::Over;
use crate::pane::composer::Composers;
use crate::pane::{conversation, standing, Standing};
use crate::shell::Screen;
use crate::store::fetch::Need;
use crate::store::Store;
use crate::term::{Copied, Display, NotCopied, Shape};
use crate::tokens::Theme;
use crate::view::{Jumps, Place, Viewpoint};
use crate::words::{copying, Act, Moment};

/// How long copied text stays in the clipboard.
const CLIPBOARD: Duration = Duration::from_secs(30);

/// What the user is told when a review of theirs is cancelled while a message
/// was being sent.
const NOT_SENT: &str = Act::Send.at(Moment::Refused);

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
    /// Where "next that needs you" went, so that it goes on fairly.
    visits: attention::Visits,
    /// Where a jump began that ends when the Host opened its pane.
    leaving: Option<Place>,
    /// The sessions there are, by id alone, for when ours is deleted.
    others: Vec<SessionId>,
    focus: Focus<Over>,
    keymap: Keymap,
    theme: Theme,
    toasts: Toasts,
    show_sidebar: bool,
    /// The last picker closed, to open again as it was.
    last_picker: Option<Over>,
    menu_page: usize,

    frames: Frames,
    /// Where panes are drawn while they slide to where they are.
    motions: Motions<PaneId>,
    /// When this client began: the clock the slides are timed on.
    began: Instant,
    /// Something that works beside us has more to show.
    more: Arc<Notify>,
    screen: Screen,
    /// The numbers of the tree's nodes, kept from frame to frame.
    ids: crate::a11y::Ids,
    /// The last frame as a tree.
    root: Option<crate::a11y::Node>,
    /// The tree a reader was last shown, which requests are checked against.
    published: Published,
    /// Requests that were acted on and are answered after the next frame,
    /// each with the revision it was made at.
    answering: Vec<(oneshot::Sender<Answer>, u64)>,
    dragging: Option<Border>,
    enhanced_keyboard: bool,
    marks_pastes: bool,
    /// What is known of the terminal, with the evidence, for the doctor.
    terminal_facts: Vec<(&'static str, String, String)>,
    /// The terminal's own text and ground, once it said them.
    terminal_colours: Option<([u8; 3], [u8; 3])>,
    burst: Burst,
    /// The terminal has the focus, so what is on screen is being read.
    watched: bool,
    /// The window's focus changed, to tell readers of the tree.
    window: Option<bool>,
    /// When the terminal is next to be tended, while it is owed that.
    tend_due: Option<Instant>,
    /// The number typed before the action now running, when the action is
    /// not one that a count repeats.
    number: Option<u32>,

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
    /// Text the system clipboard would not take, to send through the
    /// terminal by the loop that holds it.
    through_terminal: Option<String>,
    /// The conversation as plain text, to show on the terminal's own
    /// screen by the loop that holds it.
    plain: Option<String>,
    /// The terminal's own screen is shown: the next key returns.
    outside: bool,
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
        theme: Theme,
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
            visits: attention::Visits::default(),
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
            motions: Motions::new(!config.animations),
            began: Instant::now(),
            more: Arc::new(Notify::new()),
            screen: Screen::default(),
            ids: crate::a11y::Ids::default(),
            root: None,
            published: Published::default(),
            answering: Vec::new(),
            dragging: None,
            enhanced_keyboard: false,
            marks_pastes: true,
            terminal_facts: Vec::new(),
            terminal_colours: None,
            burst: Burst::default(),
            watched: true,
            window: None,
            tend_due: None,
            number: None,
            read: HashMap::new(),
            reported: HashMap::new(),
            read_due: None,
            left_unread: None,
            typing: None,
            withdrawn: HashSet::new(),
            clipboard: None,
            clear_clipboard: None,
            through_terminal: None,
            plain: None,
            outside: false,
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
        self.terminal_facts = terminal.facts();
        let mut asked = terminal.requests();
        let woke = terminal.woke();
        let more = Arc::clone(&self.more);
        // The grammars of code unpack beside the loop. Code is plain until
        // they are there, and drawn again when they are.
        let loaded = Arc::clone(&self.more);
        tokio::task::spawn_blocking(move || {
            crate::content::code::load();
            loaded.notify_one();
        });
        self.frames.soon();
        while !self.quit {
            if let Some(text) = self.through_terminal.take() {
                let copied = terminal.copy(&text);
                self.copied(&copied);
            }
            if let Some(text) = self.plain.take() {
                terminal.plain(&text)?;
                self.outside = true;
            }
            if let Some(focused) = self.window.take() {
                terminal.window_focused(focused);
            }
            let tended = terminal.tend();
            self.tend_due = tended.wake.map(|wait| Instant::now() + wait);
            if let Some((text, ground)) = tended.colours {
                self.follow_terminal(text, ground);
            }
            tokio::select! {
                biased;
                event = input.next() => match event {
                    // On the terminal's own screen any key returns, and is
                    // not a key for anything else. What is not a key (the
                    // window's focus, its size) changes nothing there.
                    Some(event) if self.outside => {
                        if matches!(event?, Input::Key(_)) {
                            terminal.back()?;
                            self.outside = false;
                            self.frames.soon();
                        }
                    }
                    Some(event) => self.input(event?),
                    None => break,
                },
                () = until(self.burst.due()) => {
                    for typed in self.burst.release(Instant::now()) {
                        self.typed(typed);
                    }
                }
                // Nothing of ours is drawn on the terminal's own screen.
                () = self.frames.due(), if !self.outside => {
                    // The cursor's shape says what the keys do.
                    let shape = match self.focus.mode() {
                        Mode::Insert => Shape::Bar,
                        Mode::Normal | Mode::Select | Mode::Window => Shape::Block,
                    };
                    if std::mem::take(&mut self.redraw) {
                        terminal.redraw()?;
                    }
                    terminal.draw(shape, |area, buffer| self.draw(area, buffer))?;
                    if let Some(root) = &self.root {
                        match self.ids.number(root) {
                            Ok(numbered) => {
                                let text = crate::a11y::text_form(&numbered);
                                self.published.publish(&text, &numbered);
                                terminal.describe(self.published.revision(), &text, &numbered);
                            }
                            // The cause is a key of ours, never what a
                            // person wrote.
                            Err(malformed) => tracing::warn!(%malformed, "the frame has no tree"),
                        }
                    }
                    self.answer_requests();
                }
                Some(request) = next_asked(&mut asked) => self.asked(request),
                done = self.jobs.next() => self.done(done),
                update = self.attached.next() => self.update(update),
                () = more.notified() => self.frames.soon(),
                // The terminal said something, or is to be asked: the top
                // of the loop tends it.
                () = woke.notified() => {}
                () = until(self.tend_due) => self.tend_due = None,
                () = until(self.read_due) => self.report_read(),
                () = until(self.clear_clipboard) => self.empty_clipboard(),
            }
        }
        self.empty_clipboard();
        Ok(())
    }

    /// The terminal's own colours are `text` on `ground` now. A theme that
    /// leaves its ground to the terminal is solved again for them; one
    /// that cannot read on them is kept as it was, and why is said.
    pub fn follow_terminal(&mut self, text: [u8; 3], ground: [u8; 3]) {
        self.terminal_colours = Some((text, ground));
        match self.theme.on_terminal(text, ground) {
            Ok(theme) => self.theme = theme,
            Err(refused) => self.say(
                Level::Warning,
                &format!("{}: {refused}", crate::words::asking::COLOURS_NOT_FOLLOWED),
            ),
        }
        self.frames.soon();
    }

    fn is_locked(&self) -> bool {
        matches!(self.attached.attachment().state(), State::Locked)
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
            .map_or_default(|(workspace, view)| view.layout(workspace))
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
        if copied.is_ok() {
            self.clear_clipboard = Some(Instant::now() + CLIPBOARD);
            self.say(Level::Done, copying::KEPT_HALF_A_MINUTE);
        } else {
            // No clipboard of the system's here (over SSH, on a console):
            // the terminal may carry it. The loop sends it and says so.
            self.through_terminal = Some(text.to_owned());
            self.frames.soon();
        }
    }

    /// Say what became of a copy sent through the terminal. No terminal
    /// says whether it took one, and one sent that way cannot be emptied.
    fn copied(&mut self, copied: &Copied) {
        let why = match copied {
            Copied::Sent => return self.say(Level::Done, copying::THROUGH_TERMINAL),
            Copied::Refused(NotCopied::TooLarge) => copying::TOO_LARGE,
            Copied::Refused(NotCopied::Unwritable) => copying::NOT_TAKEN,
            Copied::NoClipboard => {
                return self.say(Level::Warning, Act::Copy.at(Moment::BrokeOff));
            }
        };
        let refused = Act::Copy.at(Moment::Refused);
        self.say(Level::Warning, &format!("{refused}: {why}"));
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

/// The next request of a reader of the tree; never, where there is none.
async fn next_asked(
    asked: &mut Option<tokio::sync::mpsc::UnboundedReceiver<crate::a11y::Asked>>,
) -> Option<crate::a11y::Asked> {
    match asked {
        Some(asked) => asked.recv().await,
        None => std::future::pending().await,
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
