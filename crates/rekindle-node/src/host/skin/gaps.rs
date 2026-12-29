//! The actions a pack can name that Rekindle has no feature for yet, and the
//! words a window shows for each (lead decision 49): the button stays, and
//! pressing it says so, with the plan row that builds it where one is known.

use rekindle_types::dto::skin_action::SkinAction as A;
use rekindle_types::dto::skin_run::SkinRun;

/// A feature gap's answer, with the words the window shows: the action's
/// user-facing name and, where known, the plan row that builds it.
pub(super) fn not_built(action: &A) -> SkinRun {
    let (name, row) = name_of(action);
    let message = match row {
        Some(row) => format!("{name} isn't in Rekindle yet (plan {row})"),
        None => format!("{name} isn't in Rekindle yet"),
    };
    SkinRun::NotBuiltYet {
        action: action.clone(),
        message,
    }
}

/// Each gap action's user-facing name and plan row (the table in SK2-T1a's
/// mapping: lobbies G6, media G14, search G11, overlay G15–G18, menus G9).
fn name_of(action: &A) -> (String, Option<&'static str>) {
    const OVERLAY: Option<&str> = Some("E7.2 G15–G18");
    let name = |s: &str| s.to_owned();
    match action {
        A::OpenSelected => (name("Opening a picture or video"), Some("E7.2 G14")),
        A::UploadSelected => (name("Uploading a picture or video"), Some("E7.2 G14")),
        A::DeleteSelected => (name("Deleting a picture or video"), Some("E7.2 G14")),
        // Search answers a gap only in the pictures and videos views (G11).
        A::SearchFor => (name("Searching pictures and videos"), Some("E7.2 G14")),
        A::ShowWindow => (name("Showing the in-game overlay"), OVERLAY),
        A::HideWindow => (name("Hiding the in-game overlay"), OVERLAY),
        A::DialogOk | A::DialogCancel => (name("The overlay's dialogs"), OVERLAY),
        A::EnableOverlay(_) | A::DisableOverlay(_) => {
            (name("Turning overlay parts on and off"), OVERLAY)
        }
        A::UpdateClock => (name("The overlay clock"), OVERLAY),
        A::TackWindow | A::UntackWindow => (name("Pinning overlay windows"), OVERLAY),
        A::OpenOverlayOptions => (name("Overlay options"), OVERLAY),
        A::AttachedClose => (name("Closing an attached overlay window"), OVERLAY),
        A::BrowseBack | A::BrowseForward => (name("The overlay browser"), OVERLAY),
        A::Menu(m) | A::ContextMenu(m) => (format!("The {m:?} menu"), Some("E7.2 G9")),
        other => (format!("{other:?}"), None),
    }
}
