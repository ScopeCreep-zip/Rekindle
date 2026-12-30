//! Our own settings, and the doctor.

use rekindle_client::fmt::{abbreviate_key, format_uptime};
use rekindle_client::{ClientError, DaemonClient};
use rekindle_ipc::protocol::{friend, node, IpcRequest};
use rekindle_types::display::CheckStatus;
use rekindle_types::dto::friends::{qr_text, FriendCodeView};
use rekindle_types::dto::presence::{GameTotalView, OwnPresenceView};
use rekindle_types::presence::SessionStatus;

use super::{game_time, Contents};
use crate::overlay::picker::{Choice, Does};
use crate::pane::list::Row;

pub(super) async fn settings(client: &DaemonClient) -> Result<Contents, ClientError> {
    let status = client.ask(node::Status).await?;
    let own: OwnPresenceView = client.ask_as(IpcRequest::PresenceGet).await?;
    let code: FriendCodeView = client.ask(friend::Code).await?;
    let totals: Vec<GameTotalView> = client.ask_as(IpcRequest::GameTotalsGet).await?;
    let mut page = Contents::titled("Settings");
    page.heading("You");
    let name = status.identity_display_name.unwrap_or_default();
    let key = status.identity_public_key.unwrap_or_default();
    page.entry(
        &name,
        &abbreviate_key(&key),
        Some("Your name and key".to_owned()),
        vec![Choice::new("Copy the key", Ok(Does::Copy(key)))],
    );
    let statuses = [
        ("Online", SessionStatus::Online),
        ("Away", SessionStatus::Away),
        ("Busy", SessionStatus::Busy),
        ("Invisible", SessionStatus::Invisible),
    ];
    let set = statuses
        .into_iter()
        .map(|(label, status)| Choice::ask(label, IpcRequest::PresenceSet { status }))
        .collect();
    let message = (!own.status_message.is_empty()).then_some(own.status_message);
    page.entry("Your status", own.status.as_wire_str(), message, set);
    page.heading("Your friend code");
    page.entry(
        &code.url,
        "",
        Some("Whoever has it can ask to be your friend".to_owned()),
        vec![
            Choice::new("Copy it", Ok(Does::Copy(code.url.clone()))),
            Choice::ask("Replace it", IpcRequest::from(friend::TokenRotate)),
        ],
    );
    for line in qr_text(&code.qr_rows).lines() {
        page.rows.push(Row {
            text: line.to_owned(),
            ..Row::default()
        });
    }
    game_time(&mut page, client, &totals);
    Ok(page)
}

pub(super) async fn doctor(client: &DaemonClient) -> Result<Contents, ClientError> {
    let status = client.ask(node::Status).await?;
    let count = |wanted: CheckStatus| {
        let checks = status.checks.iter();
        checks.filter(|check| check.status == wanted).count()
    };
    let mut page = Contents::titled(&format!(
        "Doctor: {} passed, {} warnings, {} failed",
        count(CheckStatus::Pass),
        count(CheckStatus::Warn),
        count(CheckStatus::Fail),
    ));
    page.note(&format!(
        "up {}  {} peers  {} {}",
        format_uptime(status.uptime_secs),
        status.peer_count,
        status.attachment,
        if status.route_allocated {
            "route held"
        } else {
            "no route"
        },
    ));
    let mut category = "";
    for check in &status.checks {
        if check.category != category {
            category = &check.category;
            page.heading(category);
        }
        let sign = match check.status {
            CheckStatus::Pass => "pass",
            CheckStatus::Warn => "WARN",
            CheckStatus::Fail => "FAIL",
        };
        let hint = check.status != CheckStatus::Pass && !check.description.is_empty();
        page.entry(
            &format!("{sign}  {}", check.id),
            &check.value,
            hint.then(|| check.description.clone()),
            Vec::new(),
        );
    }
    page.heading("This terminal");
    for line in terminal() {
        page.note(&line);
    }
    Ok(page)
}

/// What a tmux user adds so that moves go into and out of this client.
fn terminal() -> Vec<String> {
    let mut lines = vec![format!(
        "TERM={}",
        std::env::var("TERM").unwrap_or_else(|_| "not set".to_owned())
    )];
    if crate::term::tmux_pane(&crate::term::Env::of_process(true)).is_some() {
        lines.push(
            "In tmux.conf, for vim-tmux-navigator: set -g @vim_navigator_pattern \
             '(\\S+/)?(g?\\.?(view|l?n?vim?x?|fzf)(diff)?|rekindle-tui)(-wrapped)?'"
                .to_owned(),
        );
    }
    lines
}
