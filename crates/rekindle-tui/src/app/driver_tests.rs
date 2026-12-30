//! The client as a person uses it: keys go in, and what is on screen comes
//! out. Between them are the real client, the real bus and a real Host. A
//! wait is for something with a name, never for a length of time.

use std::cell::RefCell;
use std::future::Future;
use std::io;
use std::pin::{pin, Pin};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use rekindle_client::ssh_agent::SshAgent;
use rekindle_client::DaemonClient;
use rekindle_ipc::protocol::{factor, read, IpcRequest, IpcResponse};
use rekindle_ipc::{Caller, HostApi as _};
use rekindle_node::host::{test_fixtures as fixture, Host};
use rekindle_types::config::user::TuiSection;
use rekindle_types::intent::IntentProof;
use tokio::sync::{mpsc, Notify};
use tokio::time::Instant;

use super::App;
use crate::a11y::door::{Answer, Request, What};
use crate::input::key::Key;
use crate::term::{Copied, Display, Drawn, Shape};
use crate::tokens::{Chrome, Depth, Glyphs, Theme};

/// Far longer than anything waited for takes.
const LIMIT: Duration = Duration::from_secs(30);
const SAID: &str = "did you see the tag";

#[derive(Default)]
struct Shown {
    text: RefCell<String>,
    /// The frame as a tree, a node a line.
    tree: RefCell<String>,
    /// The revision of that tree.
    revision: std::cell::Cell<u64>,
    /// The runs of cells the frame named as links.
    links: RefCell<Vec<(Rect, String)>>,
    changed: Notify,
}

struct Screen {
    cells: ratatui::Terminal<TestBackend>,
    shown: Rc<Shown>,
    /// What a reader of the tree asks for, as a test sends it.
    asked: Option<mpsc::UnboundedReceiver<crate::a11y::Asked>>,
}

impl Display for Screen {
    fn enhanced_keyboard(&self) -> bool {
        true
    }

    fn marks_pastes(&self) -> bool {
        true
    }

    fn facts(&self) -> Vec<(&'static str, String, String)> {
        Vec::new()
    }

    fn draw(
        &mut self,
        _: Shape,
        render: impl FnOnce(Rect, &mut Buffer) -> Drawn,
    ) -> io::Result<()> {
        let mut links = Vec::new();
        let Ok(drawn) = self.cells.draw(|frame| {
            let area = frame.area();
            let drawn = render(area, frame.buffer_mut());
            links = drawn.links;
            if let Some(cursor) = drawn.cursor {
                frame.set_cursor_position(cursor);
            }
        });
        *self.shown.links.borrow_mut() = links;
        let width = usize::from(drawn.area.width);
        let rows = drawn.buffer.content().chunks(width);
        let text: Vec<String> = rows
            .map(|row| row.iter().map(ratatui::buffer::Cell::symbol).collect())
            .collect();
        *self.shown.text.borrow_mut() = text.join("\n");
        self.shown.changed.notify_one();
        Ok(())
    }

    fn redraw(&mut self) -> io::Result<()> {
        let Ok(()) = self.cells.clear();
        Ok(())
    }

    fn describe(&mut self, revision: u64, tree: &str, _: &[crate::a11y::Numbered<'_>]) {
        tree.clone_into(&mut self.shown.tree.borrow_mut());
        self.shown.revision.set(revision);
        // The tree follows its frame: whoever waits for it is told again.
        self.shown.changed.notify_one();
    }

    fn requests(&mut self) -> Option<mpsc::UnboundedReceiver<crate::a11y::Asked>> {
        self.asked.take()
    }

    fn window_focused(&mut self, _: bool) {}

    /// A screen with no terminal behind it says nothing.
    fn woke(&self) -> std::sync::Arc<Notify> {
        std::sync::Arc::new(Notify::new())
    }

    fn tend(&mut self) -> crate::term::Tended {
        crate::term::Tended::default()
    }

    /// A screen with no terminal behind it has no clipboard.
    fn copy(&mut self, _: &str) -> Copied {
        Copied::NoClipboard
    }

    /// The terminal's own screen, as a test reads it: the text alone.
    fn plain(&mut self, text: &str) -> io::Result<()> {
        *self.shown.text.borrow_mut() = format!("PLAIN\n{text}");
        self.shown.changed.notify_one();
        Ok(())
    }

    fn back(&mut self) -> io::Result<()> {
        self.redraw()
    }
}

/// The Host is the desktop's and is locked, before and after a restart. The
/// terminal unlocks it: no window helps.
struct Driver {
    dir: tempfile::TempDir,
    host: Option<Arc<Host>>,
    typed: mpsc::UnboundedSender<io::Result<Event>>,
    /// Asks for a node of the tree, as assistive technology does.
    ask: mpsc::UnboundedSender<crate::a11y::Asked>,
    shown: Rc<Shown>,
    running: Pin<Box<dyn Future<Output = anyhow::Result<()>>>>,
    _agent: Option<Agent>,
    _alone: tokio::sync::MutexGuard<'static, ()>,
}

/// The terminal a client is run in front of.
#[derive(Clone, Copy)]
struct Terminal {
    /// Columns, then rows.
    size: (u16, u16),
    /// A shipped theme by name; the configured one when `None`.
    theme: Option<&'static str>,
    depth: Depth,
    glyphs: Glyphs,
    chrome: Chrome,
}

/// The client finds the bus and the agent through the environment, which the
/// tests of one process share.
static ALONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// OpenSSH's own agent, holding one new key.
struct Agent {
    process: std::process::Child,
    socket: std::path::PathBuf,
}

impl Agent {
    fn start(dir: &std::path::Path) -> Self {
        let (socket, key) = (dir.join("agent"), dir.join("key"));
        let process = std::process::Command::new("ssh-agent")
            .arg("-D")
            .arg("-a")
            .arg(&socket)
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("ssh-agent runs");
        let agent = Self { process, socket };
        let run = |program: &mut std::process::Command| {
            let ran = program.output().expect("it runs");
            assert!(ran.status.success(), "{ran:?}");
        };
        let made = std::process::Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-f"])
            .arg(&key)
            .output();
        assert!(made.expect("ssh-keygen runs").status.success());
        while !agent.socket.exists() {
            std::thread::yield_now();
        }
        run(std::process::Command::new("ssh-add")
            .arg(&key)
            .env("SSH_AUTH_SOCK", &agent.socket));
        agent
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

/// Enrol the agent's key for `identity`, as `identity ssh enroll` does.
async fn enrol(host: &Host, identity: &str, agent: &std::path::Path) {
    let query = factor::Query {
        identity: identity.to_owned(),
    };
    let answer = host.call(Caller::shell(), query.into()).await;
    let factors = read::<factor::Query>(answer).expect("the factors are told");
    let mut agent = SshAgent::at(agent).await.expect("an agent");
    let keys = agent.keys().await.expect("its keys");
    let request = agent.enrol(&keys[0], &factors).await.expect("a signature");
    let held = host.call(Caller::shell(), request.into()).await;
    let IpcResponse::IntentRequired(review) = held else {
        panic!("it is protected");
    };
    let passphrase = rekindle_test_fixtures::PASSPHRASE.to_owned().into();
    let commit = IpcRequest::IntentCommit {
        intent_id: review.intent_id,
        proof: IntentProof::Passphrase(passphrase),
    };
    let done = host.call(Caller::shell(), commit).await;
    assert!(matches!(done, IpcResponse::Ok { .. }), "{done:?}");
}

impl Driver {
    /// Ann's Host, with a friend Bob who wrote to her, and a terminal of 120
    /// by 40 in front of it that is not let in yet. With an agent, a key in
    /// it opens Ann's identity.
    async fn start(with_agent: bool) -> Self {
        // The least a terminal can be: every state is proved to show with
        // no colour and plain marks.
        let least = Terminal {
            size: (120, 40),
            theme: None,
            depth: Depth::NoColour,
            glyphs: Glyphs::ASCII,
            chrome: Chrome::Quiet,
        };
        Self::start_on(with_agent, least).await
    }

    /// The same, in front of the terminal `on`.
    async fn start_on(with_agent: bool, on: Terminal) -> Self {
        let alone = ALONE.lock().await;
        let dir = tempfile::tempdir().expect("a folder");
        for (name, folder) in [
            ("HOME", "home"),
            ("XDG_CONFIG_HOME", "config"),
            ("XDG_DATA_HOME", "data"),
            ("XDG_RUNTIME_DIR", "run"),
        ] {
            let folder = dir.path().join(folder);
            std::fs::create_dir(&folder).expect("a folder in it");
            std::env::set_var(name, folder);
        }
        let host = fixture::served_host(&dir).await;
        let ann = fixture::create_ann(&host).await.public_key;
        let bob = fixture::friend_key();
        fixture::befriend(&host, &ann, &bob).await;
        fixture::receive_dm(&host, &ann, &bob, SAID).await;
        let agent = with_agent.then(|| Agent::start(dir.path()));
        if let Some(agent) = &agent {
            std::env::set_var("SSH_AUTH_SOCK", &agent.socket);
            enrol(&host, &ann, &agent.socket).await;
        } else {
            std::env::remove_var("SSH_AUTH_SOCK");
        }
        // It is left locked: the terminal unlocks it.
        let locked = host
            .call(
                Caller::shell(),
                IpcRequest::from(rekindle_ipc::protocol::identity::Lock),
            )
            .await;
        assert!(matches!(locked, IpcResponse::Ok { .. }), "{locked:?}");

        let shown = Rc::new(Shown::default());
        let (typed, mut keys) = mpsc::unbounded_channel();
        let (ask, asked) = mpsc::unbounded_channel();
        let mut screen = Screen {
            cells: {
                let (columns, rows) = on.size;
                let Ok(screen) = ratatui::Terminal::new(TestBackend::new(columns, rows));
                screen
            },
            shown: Rc::clone(&shown),
            asked: Some(asked),
        };
        let running = Box::pin(async move {
            let config = TuiSection::default();
            let name = on.theme.unwrap_or(config.theme.as_str());
            let theme = Theme::load(name, on.depth, on.glyphs)?.with_chrome(on.chrome);
            let connect = Arc::new(|_| Box::pin(DaemonClient::connect()) as _);
            let mut app = App::new(config, None, connect, theme);
            let input = futures_util::stream::poll_fn(move |cx| keys.poll_recv(cx));
            app.run(&mut screen, input).await
        });
        Self {
            dir,
            host: Some(host),
            typed,
            ask,
            shown,
            running,
            _agent: agent,
            _alone: alone,
        }
    }

    /// Do `work` while the client goes on running.
    async fn during<T>(&mut self, work: impl Future<Output = T>) -> T {
        let mut work = pin!(work);
        tokio::select! {
            done = &mut work => done,
            ended = &mut self.running => panic!("the client ended: {ended:?}"),
        }
    }

    /// Wait until `holds` is true of what is on screen.
    async fn until(&mut self, what: &str, holds: impl Fn(&str) -> bool) {
        let deadline = Instant::now() + LIMIT;
        let shown = Rc::clone(&self.shown);
        while !holds(&shown.text.borrow()) {
            let changed = tokio::time::timeout_at(deadline, shown.changed.notified());
            assert!(
                self.during(changed).await.is_ok(),
                "not on screen: {what}\n{}",
                shown.text.borrow()
            );
        }
    }

    fn press(&self, code: KeyCode, modifiers: KeyModifiers) {
        let key = Event::Key(KeyEvent::new(code, modifiers));
        self.typed.send(Ok(key)).expect("the client reads keys");
    }

    /// Press the keys of `chord`, written as a keymap writes them.
    fn keys(&self, chord: &str) {
        for key in Key::parse_chord(chord).expect("a chord") {
            let (code, modifiers) = key.parts();
            let pressed = terminput::KeyEvent::new(code).modifiers(modifiers);
            let key = Event::Key(terminput_crossterm::to_crossterm_key(pressed));
            self.typed.send(Ok(key)).expect("the client reads keys");
        }
    }

    fn write(&self, text: &str) {
        for typed in text.chars() {
            self.press(KeyCode::Char(typed), KeyModifiers::NONE);
        }
    }

    /// The number of the first node of the tree whose line has every one
    /// of `words`.
    fn node(&self, words: &[&str]) -> crate::a11y::NodeId {
        let tree = self.shown.tree.borrow();
        let line = tree
            .lines()
            .find(|line| words.iter().all(|word| line.contains(word)));
        let number = line
            .and_then(|line| line.split_whitespace().next())
            .and_then(|number| number.parse().ok())
            .unwrap_or_else(|| panic!("a node with {words:?} in the tree:\n{tree}"));
        crate::a11y::NodeId(number)
    }

    /// Ask through the door, against the tree at `revision`, and wait for
    /// the one answer.
    async fn request(&mut self, revision: u64, what: What) -> Answer {
        let (answer, answered) = tokio::sync::oneshot::channel();
        let request = Request { revision, what };
        self.ask
            .send(crate::a11y::Asked::Request(request, answer))
            .expect("the client takes requests");
        let answered = tokio::time::timeout(LIMIT, answered);
        let answer = self.during(answered).await.expect("answered in time");
        answer.expect("every request is answered")
    }

    async fn unlock(&mut self) {
        self.until("the passphrase is asked for", |screen| {
            screen.contains("Passphrase:")
        })
        .await;
        assert!(!self.shown.text.borrow().contains("Bob"), "not let in yet");
        self.write(rekindle_test_fixtures::PASSPHRASE);
        self.keys("enter");
    }

    /// Stop the Host and start another one on the same data. It is locked.
    async fn restart_host(&mut self) {
        let host = self.host.take().expect("a Host runs");
        self.during(async { host.shutdown().await.expect("it stops") })
            .await;
        drop(host);
        self.host = Some(fixture::served_host(&self.dir).await);
    }
}

#[path = "experience_tests.rs"]
mod experiences;
#[path = "gallery_tests.rs"]
mod gallery;

/// How many panes show the conversation with Bob.
fn panes(screen: &str) -> usize {
    screen.matches(SAID).count()
}

/// Whether `text` is in the history of the one pane shown, and no longer in its
/// composer, which says so when it is empty.
fn is_sent(screen: &str, text: &str) -> bool {
    screen.matches(text).count() == 1 && screen.contains("Write here")
}

/// A key in the agent opens the identity with nothing typed. A lock is meant:
/// the agent, which still holds the key, does not undo it.
#[tokio::test]
async fn an_ssh_key_opens_it_and_a_lock_stays() {
    let mut ann = Driver::start(true).await;
    ann.until("Bob is listed", |screen| screen.contains("Bob"))
        .await;
    let host = Arc::clone(ann.host.as_ref().expect("a Host runs"));
    let lock = host.call(
        Caller::shell(),
        IpcRequest::from(rekindle_ipc::protocol::identity::Lock),
    );
    ann.during(lock).await;
    ann.unlock().await;
    ann.until("Bob is listed again", |screen| screen.contains("Bob"))
        .await;
}

/// What is drawn is also a tree with the keyboard on one node, and the plain
/// view is the conversation's text and nothing of ours.
#[tokio::test]
async fn a_frame_is_a_tree_and_the_plain_view_is_text_alone() {
    let mut ann = Driver::start(false).await;
    ann.unlock().await;
    ann.until("Bob is listed", |screen| screen.contains("Bob"))
        .await;
    // His row is asked for by its number in the tree, with no key pressed.
    let listed = ann.shown.tree.borrow().clone();
    let row = listed
        .lines()
        .find(|line| line.contains(" item ") && line.contains("Bob"));
    let number = row
        .and_then(|line| line.split_whitespace().next())
        .and_then(|number| number.parse().ok())
        .unwrap_or_else(|| panic!("Bob has a row in the tree:\n{listed}"));
    let node = crate::a11y::NodeId(number);
    ann.ask
        .send(crate::a11y::Asked::Activate(node))
        .expect("the client takes requests");
    ann.until("his message is shown", |screen| panes(screen) == 1)
        .await;
    let tree = ann.shown.tree.borrow().clone();
    assert!(tree.contains(&format!("= \"{SAID}\"")), "{tree}");
    let message = tree.lines().find(|line| line.contains(SAID));
    assert!(
        message.is_some_and(|line| line.contains(" message ")),
        "{tree}"
    );
    assert!(
        message.is_some_and(|line| line.contains("*relayed")),
        "{tree}"
    );
    assert_eq!(tree.matches("*focused").count(), 1, "{tree}");
    assert!(tree.starts_with("1 window \"Rekindle\"\n"), "{tree}");

    ann.keys("Y");
    ann.until("the plain view shows his message", |screen| {
        screen.starts_with("PLAIN") && screen.contains(SAID)
    })
    .await;
    assert!(
        !ann.shown.text.borrow().contains("NORMAL"),
        "none of our chrome"
    );
    ann.keys("j");
    ann.until("any key comes back", |screen| {
        !screen.starts_with("PLAIN") && panes(screen) == 1
    })
    .await;
}

/// The layout a restart gives back is used, not only looked at: the first
/// close after one is where it goes wrong.
#[tokio::test]
async fn a_layout_is_there_after_a_restart_and_works() {
    let mut ann = Driver::start(false).await;
    ann.unlock().await;
    ann.until("Bob is listed", |screen| screen.contains("Bob"))
        .await;
    ann.keys("j enter");
    ann.until("his message is shown", |screen| panes(screen) == 1)
        .await;

    ann.keys("i");
    ann.write("pulling it now");
    ann.keys("enter esc");
    ann.until("the message left the composer for the history", |screen| {
        is_sent(screen, "pulling it now")
    })
    .await;
    ann.keys("ctrl-w v");
    ann.until("two panes are drawn", |screen| panes(screen) == 2)
        .await;

    ann.restart_host().await;
    ann.unlock().await;
    ann.until("both panes are back", |screen| panes(screen) == 2)
        .await;
    assert_eq!(
        ann.shown.text.borrow().matches("pulling it now").count(),
        2,
        "once in each pane"
    );
    ann.keys("ctrl-w z");
    ann.until("one pane fills the stage", |screen| panes(screen) == 1)
        .await;
    ann.keys("ctrl-w z");
    ann.until("the layout is as it was", |screen| panes(screen) == 2)
        .await;
    ann.keys("ctrl-w q");
    ann.until("one pane is left", |screen| panes(screen) == 1)
        .await;
    ann.keys("i");
    ann.write("still here");
    ann.keys("enter esc");
    ann.until("a send works after it", |screen| {
        is_sent(screen, "still here")
    })
    .await;
}
