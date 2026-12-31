//! Whether Rekindle works, and what to do where it does not. What stands in
//! the way comes first and says what it means; every measurement is beside
//! it, under a plain name, with the name the Host gives it in its meaning.

use rekindle_client::attach::{Ended, State};
use rekindle_client::fmt::format_uptime;
use rekindle_client::{ClientError, DaemonClient};
use rekindle_ipc::protocol::node;
use rekindle_types::display::{Check, CheckStatus, StatusSnapshot};

use super::{Contents, Page};
use crate::input::action::Action;
use crate::overlay::picker::Does;
use crate::pane::list::{Item, Row};
use crate::store::Network;

/// What a check of the Host is called, and what it means when it does not
/// pass: what the person will notice, and what happens next.
struct Meaning {
    id: &'static str,
    name: &'static str,
    trouble: &'static str,
}

const MEANINGS: &[Meaning] = &[
    Meaning {
        id: "node.state",
        name: "Rekindle service",
        trouble: "It is not ready. Nothing is sent or received until it is.",
    },
    Meaning {
        id: "node.transport",
        name: "Network service",
        trouble: "It did not start, so nothing can be sent or received.",
    },
    Meaning {
        id: "node.audit_chain",
        name: "Activity record",
        trouble: "It is closed while no profile is unlocked.",
    },
    Meaning {
        id: "transport.status",
        name: "Network service",
        trouble: "It did not start, so nothing can be sent or received.",
    },
    Meaning {
        id: "transport.attachment",
        name: "Network link",
        trouble: "The link is weak or missing. Check internet connectivity and each conversation's delivery status.",
    },
    Meaning {
        id: "transport.public_internet",
        name: "Reachable from the internet",
        trouble: "The router may hold back connections from others. Messages can take longer.",
    },
    Meaning {
        id: "transport.route",
        name: "Private route",
        trouble: "Peers cannot reach this service through a private route. Check the network connection.",
    },
    Meaning {
        id: "transport.peer_count",
        name: "Known peers",
        trouble: "No peers are reported. This service may be isolated; check internet connectivity.",
    },
    Meaning {
        id: "network.status",
        name: "Network service",
        trouble: "It did not start, so nothing can be sent or received.",
    },
    Meaning {
        id: "network.peers_total",
        name: "Known peers",
        trouble: "No peers are reported. This service may be isolated; check internet connectivity.",
    },
    Meaning {
        id: "network.peers_healthy",
        name: "Peers that answer",
        trouble: "None answers now. Rekindle keeps trying.",
    },
    Meaning {
        id: "network.peers_degraded",
        name: "Slow peers",
        trouble: "Messages to them can take longer.",
    },
    Meaning {
        id: "network.peers_circuit_open",
        name: "Peers that do not answer",
        trouble: "Messages to them wait. Rekindle tries them again by itself.",
    },
    Meaning {
        id: "crypto.signing_key",
        name: "Signing key",
        trouble: "It is not loaded while the profile is locked.",
    },
    Meaning {
        id: "crypto.mek_cache",
        name: "Channel keys",
        trouble: "Some messages cannot be read yet.",
    },
    Meaning {
        id: "storage.identities",
        name: "Profiles on this device",
        trouble: "There is none that can be read.",
    },
    Meaning {
        id: "storage.identity_db",
        name: "Stored messages",
        trouble: "They are closed while no profile is unlocked.",
    },
    Meaning {
        id: "storage.config_dir",
        name: "Settings folder",
        trouble: "It is missing, so settings cannot be kept.",
    },
    Meaning {
        id: "identity.initialized",
        name: "Profile unlocked",
        trouble: "No profile is in use.",
    },
    Meaning {
        id: "identity.dht_records",
        name: "Published profile",
        trouble: "It is still being published. New friends may not find it yet.",
    },
    Meaning {
        id: "crypto.prekeys",
        name: "New conversation readiness",
        trouble: "Somebody new may not be able to write first. The evidence is under All checks.",
    },
    Meaning {
        id: "identity.communities",
        name: "Joined communities",
        trouble: "The service could not report joined communities.",
    },
    Meaning {
        id: "subscriptions.gossip_meshes",
        name: "Community update connections",
        trouble: "Community updates may be delayed.",
    },
    Meaning {
        id: "subscriptions.poll_loop",
        name: "Update polling",
        trouble: "Updates may be delayed.",
    },
    Meaning {
        id: "subscriptions.status",
        name: "Live updates",
        trouble: "They have not started. New messages may come late.",
    },
];

/// The checks whose value stands on the page already, or is the profile's.
const SHOWN_ELSEWHERE: &[&str] = &[
    "node.uptime",
    "transport.peer_count",
    "identity.public_key",
    "identity.display_name",
];

fn name_of(check: &Check) -> &str {
    MEANINGS
        .iter()
        .find(|meaning| meaning.id == check.id)
        .map_or(check.id.as_str(), |meaning| meaning.name)
}

/// What `check` means now that it did not pass. One this client has no words
/// for is told in the Host's.
fn trouble_of(check: &Check) -> &str {
    MEANINGS
        .iter()
        .find(|meaning| meaning.id == check.id)
        .map_or(check.description.as_str(), |meaning| meaning.trouble)
}

/// What stands in the way, the worst first, each thing once.
fn troubles(checks: &[Check]) -> Vec<&Check> {
    let mut found: Vec<&Check> = Vec::new();
    for wanted in [CheckStatus::Fail, CheckStatus::Warn] {
        for check in checks.iter().filter(|check| check.status == wanted) {
            if !found.iter().any(|held| name_of(held) == name_of(check)) {
                found.push(check);
            }
        }
    }
    found
}

pub(super) async fn load(client: &DaemonClient) -> Result<Contents, ClientError> {
    let status: StatusSnapshot = client.ask(node::Status).await?;
    Ok(measured(&status))
}

fn measured(status: &StatusSnapshot) -> Contents {
    let mut page = Contents::titled(Page::Connection.title());
    page.heading("Needs attention");
    let troubles = troubles(&status.checks);
    if troubles.is_empty() {
        page.note("No warnings or failures reported. Check delivery on each message.");
    }
    for check in &troubles {
        let word = match check.status {
            CheckStatus::Fail => "Not working",
            CheckStatus::Warn | CheckStatus::Pass => "Limited",
        };
        page.fact(name_of(check), word, Some(trouble_of(check)));
        if let Some(row) = page.rows.last_mut() {
            row.alert = true;
        }
    }
    page.heading("Network");
    page.fact("Known peers", &status.peer_count.to_string(), None);
    page.fact(
        "Peers that answer",
        &status.circuit_summary.healthy.to_string(),
        None,
    );
    page.fact("Private route", yes(status.route_allocated), None);
    page.fact(
        "Reachable from the internet",
        yes(status.public_internet_ready),
        None,
    );
    page.fact("Network uptime", &format_uptime(status.uptime_secs), None);
    let rest = status
        .checks
        .iter()
        .filter(|check| !SHOWN_ELSEWHERE.contains(&check.id.as_str()));
    page.heading("All checks");
    page.fact("Service build", "", Some(&status.build.to_string()));
    page.fact(
        "TUI build",
        "",
        Some(&rekindle_ipc::build_identity::current(rekindle_ipc::message::BUILD_ID).to_string()),
    );
    for check in rest {
        let state = match check.status {
            CheckStatus::Pass => "Passed",
            CheckStatus::Warn => "Warning",
            CheckStatus::Fail => "Failed",
        };
        let evidence = if check.description.is_empty() {
            format!("{state} · {}", check.id)
        } else {
            format!("{state} · {} · {}", check.id, check.description)
        };
        page.fact(name_of(check), &format!("{state} · {}", check.value), None);
        if let Some(row) = page.rows.last_mut() {
            row.alert = check.status != CheckStatus::Pass;
            // The Host's own name is found by the search and told on demand.
            row.alias = Some(evidence);
        }
    }
    page
}

const fn yes(is: bool) -> &'static str {
    if is {
        "Yes"
    } else {
        "No"
    }
}

pub const BUILD: &str = "cargo build --release -p rekindle-node -p rekindle-tui -p rekindle-cli";

/// A mismatched installation needs repair before reconnect can succeed.
pub fn recovery(state: &State, pending: bool, report: Option<&str>) -> Option<Contents> {
    let explanation = match state {
        State::Ended(Ended::StaleDaemon) => {
            "Installed rekindled is incompatible with this client. The attempted service was stopped. Install matching binaries."
        }
        State::Ended(Ended::OtherBuild) => {
            "The running service is incompatible with this client. Restart to use the installed rekindled."
        }
        State::Ended(Ended::Wiped | Ended::Deleted)
        | State::Detached
        | State::Opening { .. }
        | State::GaveUp { .. }
        | State::Locked
        | State::Live { .. } => return None,
    };
    let mut page = Contents::titled("Connection · Repair required");
    page.heading("Restore connection");
    page.fact(
        "Connection",
        "Blocked by different builds",
        Some(explanation),
    );
    restart_action(&mut page, pending, report);
    page.action(
        "Retry after repair",
        Action::Reconnect,
        "Reconnect after installing matching binaries.",
    );
    page.action("Exit Rekindle", Action::Detach, "Return to the terminal.");
    page.note("");
    page.note("Repair the installation");
    page.fact(
        "Installed app",
        "Install one matching release",
        Some("Install the client and service from the same release, then relaunch Rekindle."),
    );
    page.fact(
        "Source checkout",
        "Build all three executables together",
        Some(
            "Build in the development shell, then launch rekindle-tui from that target directory.",
        ),
    );
    page.operation(
        "Copy source-build command",
        BUILD,
        None,
        Does::Copy(BUILD.to_owned()),
    );
    Some(page)
}

/// Recovery stays actionable even when no Host can answer requests.
pub fn restart_control(page: &mut Contents, pending: bool, report: Option<&str>) {
    page.heading("Service recovery");
    restart_action(page, pending, report);
}

fn restart_action(page: &mut Contents, pending: bool, report: Option<&str>) {
    if let Some(report) = report {
        page.fact("Restart status", "", Some(report));
    }
    page.operation(
        "Restart rekindled",
        "Restart the installed service and reconnect. Disconnects local clients; confirmation required.",
        pending.then_some("Restart in progress. Wait for its result."),
        Does::Prompt(crate::overlay::prompt::Asking::RestartDaemon),
    );
}

/// What this client knows itself, also while the Host does not answer.
pub fn here(state: &State, network: &Network) -> Vec<Row> {
    let mut page = Contents::default();
    page.heading("Now");
    let (word, means) = match state {
        State::Live { .. } => ("Connected", None),
        State::Opening { .. } => ("Connecting", Some("Rekindle keeps trying by itself.")),
        State::GaveUp { .. } => (
            "Not reached",
            Some("Rekindle stopped trying. What you wrote is kept."),
        ),
        State::Locked => ("Locked", Some("Unlock the profile to go on.")),
        State::Detached => ("Not started", None),
        State::Ended(_) => ("Ended", None),
    };
    let live = matches!(state, State::Live { .. });
    page.fact("Rekindle service", word, means);
    if let Some(row) = page.rows.last_mut() {
        row.alert = !live && !matches!(state, State::Opening { .. });
    }
    if let State::Ended(why) = state {
        page.note(&why.to_string());
    }
    if live {
        let (word, means) = match (network.paused, network.attached) {
            (true, _) => (
                "Paused",
                Some("Nothing is sent or received until it goes on."),
            ),
            (false, true) => ("Connected", None),
            (false, false) => (
                "Not connected",
                Some("Messages wait and are sent when it is back."),
            ),
        };
        page.fact("Network", word, means);
        if let Some(row) = page.rows.last_mut() {
            row.alert = means.is_some();
        }
    }
    let can_retry = matches!(
        state,
        State::GaveUp { .. } | State::Ended(Ended::OtherBuild | Ended::StaleDaemon)
    );
    if can_retry {
        page.rows.push(Row {
            detail: Some(Action::Reconnect.help().to_owned()),
            ..Row::new(
                Item::Run(Action::Reconnect),
                crate::words::sentence(Action::Reconnect.label()),
            )
        });
    }
    page.rows
}

/// What this terminal is, for whoever sets one up.
pub fn terminal() -> Vec<Row> {
    let mut page = Contents::default();
    let term = std::env::var("TERM").unwrap_or_else(|_| "not set".to_owned());
    page.heading("This terminal");
    page.fact("TERM", &term, None);
    if crate::term::tmux_pane(&crate::term::Env::of_process(true)).is_some() {
        page.fact(
            "tmux",
            "vim-tmux-navigator",
            Some(
                "set -g @vim_navigator_pattern \
                 '(\\S+/)?(g?\\.?(view|l?n?vim?x?|fzf)(diff)?|rekindle-tui)(-wrapped)?'",
            ),
        );
    }
    page.rows
}

#[cfg(test)]
#[path = "connection_tests.rs"]
mod tests;
