use super::{reveal, show_skinned, Revealable, Show};
use parking_lot::Mutex;

/// A window that records the calls a reveal makes.
const LABEL: &str = "test-window";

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
fn a_hidden_skin_window_first_shows_and_focuses_if_gtk_staged_it() {
    let window = Fake::default();
    show_skinned(&window, Show::First, false);
    assert_eq!(*window.calls.lock(), ["show"]);

    let staged = Fake::default();
    show_skinned(&staged, Show::First, true);
    assert_eq!(*staged.calls.lock(), ["show", "unminimize", "focus"]);
}

#[test]
fn explicitly_raising_a_skin_window_shows_restores_then_focuses_it() {
    let window = Fake::default();
    show_skinned(&window, Show::Raise, false);
    assert_eq!(*window.calls.lock(), ["show", "unminimize", "focus"]);
}
