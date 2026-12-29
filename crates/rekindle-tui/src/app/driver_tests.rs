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
use ratatui::Frame;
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
use crate::input::key::Key;
use crate::input::mode::Mode;
use crate::terminal::Display;
use crate::theme::ThemeManager;

/// Far longer than anything waited for takes.
const LIMIT: Duration = Duration::from_secs(30);
const SAID: &str = "did you see the tag";

#[derive(Default)]
struct Shown {
    text: RefCell<String>,
    changed: Notify,
}

struct Screen {
    screen: ratatui::Terminal<TestBackend>,
    shown: Rc<Shown>,
}

impl Display for Screen {
    fn enhanced_keyboard(&self) -> bool {
        true
    }

    fn marks_pastes(&self) -> bool {
        true
    }

    fn draw(&mut self, _: Mode, render: impl FnOnce(&mut Frame<'_>)) -> io::Result<()> {
        let Ok(drawn) = self.screen.draw(render);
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
        let Ok(()) = self.screen.clear();
        Ok(())
    }

    fn title(&self, _: &str) {}
}

/// The Host is the desktop's and is locked, before and after a restart. The
/// terminal unlocks it: no window helps.
struct Driver {
    dir: tempfile::TempDir,
    host: Option<Arc<Host>>,
    typed: mpsc::UnboundedSender<io::Result<Event>>,
    shown: Rc<Shown>,
    running: Pin<Box<dyn Future<Output = anyhow::Result<()>>>>,
    _agent: Option<Agent>,
    _alone: tokio::sync::MutexGuard<'static, ()>,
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
        let mut screen = Screen {
            screen: {
                let Ok(screen) = ratatui::Terminal::new(TestBackend::new(120, 40));
                screen
            },
            shown: Rc::clone(&shown),
        };
        let running = Box::pin(async move {
            let config = TuiSection::default();
            let theme = ThemeManager::load(&config.theme)?;
            let connect = Arc::new(|| Box::pin(DaemonClient::connect()) as _);
            let mut app = App::new(config, None, connect, theme);
            let input = futures_util::stream::poll_fn(move |cx| keys.poll_recv(cx));
            app.run(&mut screen, input).await
        });
        Self {
            dir,
            host: Some(host),
            typed,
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
            self.press(code, modifiers);
        }
    }

    fn write(&self, text: &str) {
        for typed in text.chars() {
            self.press(KeyCode::Char(typed), KeyModifiers::NONE);
        }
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
