use super::{reveal, show_skinned, Revealable, Show};
use parking_lot::Mutex;
use rekindle_utils::log_capture::CapturedLines;

/// A window that records the calls a reveal makes.
const LABEL: &str = "call-f123456789ab";

#[derive(Default)]
struct Fake {
    calls: Mutex<Vec<&'static str>>,
}

impl Revealable for Fake {
    fn label(&self) -> &str {
        LABEL
    }

    fn show(&self) -> tauri::Result<()> {
        self.calls.lock().push("show");
        Ok(())
    }
    fn unminimize(&self) -> tauri::Result<()> {
        self.calls.lock().push("unminimize");
        Ok(())
    }
    fn show_in_background(&self) -> tauri::Result<()> {
        self.calls.lock().push("show without activation");
        Ok(())
    }
    fn set_focus(&self) -> tauri::Result<()> {
        self.calls.lock().push("focus");
        Ok(())
    }
}

/// A tray-hidden window is shown, restored even when the desktop
/// reports no minimized state, then focused (the COSMIC finding: the tray's show left it hidden).
#[test]
fn a_hidden_window_is_shown_restored_then_focused() {
    let window = Fake {
        calls: Mutex::new(Vec::new()),
    };
    reveal(&window);
    assert_eq!(*window.calls.lock(), ["show", "unminimize", "focus"]);
}

#[test]
fn a_passive_skin_load_makes_no_native_window_calls() {
    let window = Fake::default();
    show_skinned(&window, Show::InPlace, false);
    assert!(window.calls.lock().is_empty());
}

#[test]
fn an_unstaged_first_skin_window_maps_once() {
    let window = Fake::default();
    show_skinned(&window, Show::First, false);
    assert_eq!(*window.calls.lock(), ["show"]);
}

#[test]
fn a_staged_first_show_does_not_map_restore_or_activate_again() {
    let window = Fake::default();
    show_skinned(&window, Show::First, true);
    assert!(window.calls.lock().is_empty());
}

#[test]
fn background_first_show_never_requests_activation() {
    let window = Fake::default();
    show_skinned(&window, Show::Background, true);
    assert!(window.calls.lock().is_empty());
    show_skinned(&window, Show::Background, false);
    assert_eq!(*window.calls.lock(), ["show without activation"]);
}

#[test]
fn explicitly_raising_a_skin_window_shows_restores_then_focuses_it() {
    let window = Fake::default();
    show_skinned(&window, Show::Raise, false);
    assert_eq!(*window.calls.lock(), ["show", "unminimize", "focus"]);

    let staged = Fake::default();
    show_skinned(&staged, Show::Raise, true);
    assert_eq!(*staged.calls.lock(), ["show", "unminimize", "focus"]);
}

#[test]
fn dedicated_call_window_reveal_logs_its_kind() {
    let lines = CapturedLines::default();
    let writer = lines.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::DEBUG)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    tracing::subscriber::with_default(subscriber, || {
        let window = Fake::default();
        reveal(&window);
        show_skinned(&window, Show::InPlace, false);
        show_skinned(&window, Show::Background, false);
        show_skinned(&window, Show::Raise, false);
    });
    let log = lines.text();
    assert_eq!(log.lines().count(), 4);
    assert!(log.lines().all(|line| line.contains("call-*")));
    assert!(!log.contains(LABEL));
    assert!(!log.contains("f123456789ab"));
}
