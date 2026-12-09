use super::{reveal, reveal_when, RevealPermit, Revealable, ReviewRevealable};
use parking_lot::Mutex;

/// A window that records the calls a reveal makes.
#[derive(Default)]
struct Fake {
    calls: Mutex<Vec<&'static str>>,
    framed: bool,
    queued: Mutex<Option<RevealPermit>>,
}

impl Revealable for Fake {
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

impl ReviewRevealable for Fake {
    fn framed(&self) -> bool {
        self.framed
    }

    fn request_skin_raise(&self, permit: RevealPermit) {
        assert!(self.framed);
        *self.queued.lock() = Some(permit);
    }
}

/// A tray-hidden window is shown, restored even when the desktop
/// reports no minimized state, then focused (the COSMIC finding: the tray's show left it hidden).
#[test]
fn a_hidden_window_is_shown_restored_then_focused() {
    let window = Fake::default();
    reveal(&window);
    assert_eq!(*window.calls.lock(), ["show", "unminimize", "focus"]);
}

#[test]
fn framed_review_return_uses_the_skin_raise_and_rechecks_its_permission() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    let window = Fake {
        framed: true,
        ..Fake::default()
    };
    let allowed = Arc::new(AtomicBool::new(true));
    let permission = Arc::clone(&allowed);
    reveal_when(&window, move || permission.load(Ordering::SeqCst));
    assert!(window.calls.lock().is_empty());
    allowed.store(false, Ordering::SeqCst);
    let queued = window.queued.lock().take();
    assert!(!queued.expect("framed return queues a skin raise")());
}

#[test]
fn ordinary_review_return_reveals_only_when_permitted() {
    let window = Fake::default();
    reveal_when(&window, || false);
    assert!(window.calls.lock().is_empty());
    reveal_when(&window, || true);
    assert_eq!(*window.calls.lock(), ["show", "unminimize", "focus"]);
}
