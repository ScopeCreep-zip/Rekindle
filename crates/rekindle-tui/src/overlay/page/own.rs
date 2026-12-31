//! The active profile, and the settings of this client.

use rekindle_client::fmt::abbreviate_key;
use rekindle_client::{ClientError, DaemonClient};
use rekindle_ipc::protocol::{friend, node, IpcRequest};
use rekindle_types::dto::friends::{qr_text, FriendCodeView};
use rekindle_types::dto::presence::{GameTotalView, OwnPresenceView};
use rekindle_types::presence::SessionStatus;

use super::{game_time, Contents, Page};
use crate::input::action::Action;
use crate::overlay::picker::{Choice, Does, Look};
use crate::overlay::prompt::Asking;
use crate::tokens::Chrome;
use crate::words::sentence;

pub(super) fn settings() -> Contents {
    let mut page = Contents::titled(Page::Settings.title());
    page.heading("Appearance");
    page.action(
        "Theme",
        Action::Themes,
        "Colours for this client's interface. Preview each theme; Enter saves to this client's configuration and Escape cancels. (tui.theme)",
    );
    page.entry(
        &sentence(Action::PanelStyle.label()),
        "",
        Some("For this client: Quiet separates panels with space; Pipes adds borders. Preview a choice, Enter saves, Escape cancels. (tui.chrome)".to_owned()),
        vec![
            Choice::new("Quiet", Ok(Does::Look(Look::Chrome(Chrome::Quiet)))),
            Choice::new("Pipes", Ok(Does::Look(Look::Chrome(Chrome::Pipes)))),
        ],
    );
    page.heading("Accessibility");
    page.entry(
        &sentence(Action::Motion.label()),
        "",
        Some(
            "For this client: Reduced moves panels immediately; Animated slides them. Preview a choice, Enter saves, Escape cancels. (tui.animations)".to_owned(),
        ),
        vec![
            Choice::new("Reduced", Ok(Does::Look(Look::Animations(false)))),
            Choice::new("Animated", Ok(Does::Look(Look::Animations(true)))),
        ],
    );
    page.heading("Shortcuts");
    page.action(
        "Browse and change shortcuts",
        Action::Shortcuts,
        "Search by action or key. Enter opens the selected shortcut for editing; Escape returns here. Each shortcut names where it works.",
    );
    page
}

/// Who the active profile is, how it is reached, and what it may be seen as.
pub(super) async fn profile(client: &DaemonClient) -> Result<Contents, ClientError> {
    let status = client.ask(node::Status).await?;
    let own: OwnPresenceView = client.ask_as(IpcRequest::PresenceGet).await?;
    let mut page = Contents::titled(Page::Profile.title());
    page.heading("Profile");
    page.fact(
        "Name",
        status
            .identity_display_name
            .as_deref()
            .unwrap_or("Not known"),
        None,
    );
    if !own.status_message.is_empty() {
        page.fact("Status message", &own.status_message, None);
    }
    if let Some(key) = status.identity_public_key {
        page.entry(
            "Copy public key",
            &abbreviate_key(&key),
            Some(format!("What this profile is known by everywhere: {key}")),
            vec![Choice::new("Copy public key", Ok(Does::Copy(key)))],
        );
    }
    page.heading("Availability");
    for (label, status, means) in [
        ("Online", SessionStatus::Online, "Shown as here."),
        ("Away", SessionStatus::Away, "Shown as away."),
        ("Busy", SessionStatus::Busy, "Shown as busy."),
        (
            "Invisible",
            SessionStatus::Invisible,
            "Shown as offline. Messages still arrive.",
        ),
    ] {
        let in_force = own.status == status;
        page.option(
            label,
            Some(means),
            in_force,
            IpcRequest::PresenceSet { status },
        );
    }
    page.heading("Sharing");
    match client.ask(friend::Code).await {
        Ok(code) => sharing(&mut page, code),
        // The rest of the page is worth having without it.
        Err(error) => page.note(&format!("The friend link is not here now: {error}")),
    }
    let totals: Result<Vec<GameTotalView>, _> = client.ask_as(IpcRequest::GameTotalsGet).await;
    if let Ok(totals) = totals {
        game_time(&mut page, client, &totals);
    }
    Ok(page)
}

fn sharing(page: &mut Contents, code: FriendCodeView) {
    page.operation(
        "Copy friend link",
        "Whoever has it can ask to be a friend.",
        None,
        Does::Copy(code.url),
    );
    page.operation(
        "Show as QR code",
        "To be scanned from this screen.",
        None,
        Does::Show(Page::FriendQr),
    );
    page.operation(
        "Replace friend link",
        "Makes a new link. The old one stops working; friends stay friends.",
        None,
        Does::Ask(Box::new(IpcRequest::from(friend::TokenRotate))),
    );
    page.operation(
        "Use a link from someone",
        "Paste a friend link or a community invite.",
        None,
        Does::Prompt(Asking::Link),
    );
}

pub(super) async fn friend_qr(client: &DaemonClient) -> Result<Contents, ClientError> {
    let code: FriendCodeView = client.ask(friend::Code).await?;
    let mut page = Contents::titled(Page::FriendQr.title());
    page.heading("Scan to ask to be a friend");
    page.rows.push(crate::pane::list::Row {
        text: qr_text(&code.qr_rows)
            .map_err(|_| ClientError::Protocol("invalid friend QR matrix"))?,
        raster: true,
        ..crate::pane::list::Row::default()
    });
    Ok(page)
}
