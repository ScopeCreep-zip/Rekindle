//! The pages: friends, servers, a profile, a community, settings and the
//! doctor. A page is rows for a [`Picker`](super::picker::Picker) and what
//! can be done with each. The Host decides what may be done and why not.

mod community;
mod friends;
mod own;
mod servers;

use std::time::Duration;

use rekindle_client::fmt::{format_duration_ago, format_uptime, server_refusal};
use rekindle_client::infoview::{self, InfoviewLine};
use rekindle_client::{ClientError, DaemonClient};
use rekindle_ipc::protocol::IpcRequest;
use rekindle_types::dto::infoview::{InfoviewSubject, InfoviewView, TUI_WINDOW};
use rekindle_types::dto::presence::GameTotalView;
use rekindle_types::game_server::{JoinSource, ServerAddress};
use rekindle_types::subscription_events::{SubscriptionEvent, SystemEvent};

use super::picker::{Choice, Does};
use crate::pane::list::{Item, Row};
use crate::text::Safe;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Page {
    Friends,
    Servers,
    /// A friend, by key.
    Friend(String),
    /// A member as this community knows them.
    Member {
        community: String,
        pseudonym: String,
    },
    Community(String),
    Settings,
    Doctor,
}

/// What a page shows.
#[derive(Debug, Default)]
pub struct Contents {
    pub title: String,
    pub rows: Vec<Row>,
    /// By the number of the row's [`Item::Entry`].
    pub choices: Vec<Vec<Choice>>,
}

impl Contents {
    fn titled(title: &str) -> Self {
        Self {
            title: title.to_owned(),
            ..Self::default()
        }
    }

    fn heading(&mut self, text: &str) {
        self.rows.push(Row {
            heading: true,
            ..Row::note(Safe::line(text).as_str())
        });
    }

    /// A line that only says something.
    pub fn note(&mut self, text: &str) {
        self.rows.push(Row::note(Safe::block(text).as_str()));
    }

    /// A row that can be chosen when something can be done with it.
    fn entry(&mut self, text: &str, right: &str, detail: Option<String>, choices: Vec<Choice>) {
        let text = Safe::line(text);
        let item = (!choices.is_empty()).then_some(Item::Entry(self.choices.len()));
        if item.is_some() {
            self.choices.push(choices);
        }
        self.rows.push(Row {
            item,
            text: text.as_str().to_owned(),
            right: Safe::line(right).as_str().to_owned(),
            detail: detail.map(|detail| Safe::line(&detail).as_str().to_owned()),
            ..Row::default()
        });
    }

    fn infoview(&mut self, view: &InfoviewView) {
        for line in infoview::lines(view) {
            match line {
                InfoviewLine::Heading(text) => self.heading(&text),
                InfoviewLine::Row(text) => self.note(&text),
            }
        }
    }
}

impl Page {
    /// Whether `event` changes what it shows, so that it is asked for again.
    #[must_use]
    pub fn changes_with(&self, event: &SubscriptionEvent) -> bool {
        match self {
            Self::Friends => matches!(
                event,
                SubscriptionEvent::Friend(_) | SubscriptionEvent::Presence(_)
            ),
            Self::Servers => matches!(
                event,
                SubscriptionEvent::System(SystemEvent::ServersViewChanged { .. })
            ),
            Self::Friend(_) => matches!(
                event,
                SubscriptionEvent::Friend(_) | SubscriptionEvent::System(SystemEvent::Infoview(..))
            ),
            Self::Member { .. } | Self::Community(_) => matches!(
                event,
                SubscriptionEvent::Governance(_) | SubscriptionEvent::Membership(_)
            ),
            Self::Settings => matches!(event, SubscriptionEvent::Presence(_)),
            Self::Doctor => matches!(event, SubscriptionEvent::Network(_)),
        }
    }

    /// Ask the Host for everything it shows.
    ///
    /// # Errors
    /// The Host refused, or did not answer.
    pub async fn load(&self, client: &DaemonClient) -> Result<Contents, ClientError> {
        match self {
            Self::Friends => friends::friends(client).await,
            Self::Servers => servers::servers(client).await,
            Self::Friend(key) => friends::friend(client, key).await,
            Self::Member {
                community,
                pseudonym,
            } => community::member(client, community, pseudonym).await,
            Self::Community(anchor) => community::community(client, anchor).await,
            Self::Settings => own::settings(client).await,
            Self::Doctor => own::doctor(client).await,
        }
    }
}

/// How long before the node's now `at` was, in words.
fn ago(client: &DaemonClient, at: i64) -> String {
    let now = client.now_ms().unwrap_or_default();
    let passed = now.saturating_sub(u64::try_from(at).unwrap_or_default());
    format_duration_ago(Duration::from_millis(passed))
}

fn read_address(text: &str) -> Result<ServerAddress, String> {
    let bad = rekindle_types::dto::servers::ServerRefusal::BadAddress;
    ServerAddress::parse(text).map_err(|_| server_refusal(bad).to_owned())
}

fn launch(game_id: u32, server: Option<ServerAddress>, source: JoinSource) -> Does {
    Does::Ask(Box::new(IpcRequest::GameLaunch {
        game_id,
        server,
        source,
    }))
}

async fn infoview(
    client: &DaemonClient,
    subject: InfoviewSubject,
) -> Result<InfoviewView, ClientError> {
    client
        .ask_as(IpcRequest::InfoviewGet {
            subject,
            window: TUI_WINDOW.to_owned(),
        })
        .await
}

fn game_time(page: &mut Contents, client: &DaemonClient, totals: &[GameTotalView]) {
    page.heading("Game time");
    if totals.is_empty() {
        page.note("None");
    }
    for game in totals {
        let last = format!("last {}", ago(client, game.last_played));
        let played = format_uptime(game.total_secs);
        page.entry(&game.game_name, &played, Some(last), Vec::new());
    }
}
