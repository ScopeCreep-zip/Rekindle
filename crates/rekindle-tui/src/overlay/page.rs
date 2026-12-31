//! What the pages show: people, a profile, a community, game servers, the
//! settings and the connection. A page is rows under headings and what can
//! be done with each; every heading is a panel. The Host decides what may be
//! done and why not.

mod community;
pub mod connection;
mod friends;
mod group;
mod own;
mod servers;

use std::time::Duration;

use rekindle_client::fmt::{format_duration_ago, format_uptime, server_refusal};
use rekindle_client::infoview::{self, InfoviewLine};
use rekindle_client::{ClientError, DaemonClient};
use rekindle_ipc::protocol::{game, host, IpcRequest};
use rekindle_types::dto::infoview::{InfoviewSubject, InfoviewView, TUI_WINDOW};
use rekindle_types::dto::presence::GameTotalView;
use rekindle_types::game_server::{JoinSource, ServerAddress};
use rekindle_types::subscription_events::{
    ChannelMessageEvent, ConversationRef, GroupDmEvent, SubscriptionEvent, SystemEvent,
};

use super::picker::{Choice, Does};
use crate::input::action::Action;
use crate::pane::list::{Item, Row};
use crate::text::Safe;
use crate::tokens::Glyph;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Page {
    /// Friends, requests, invites and blocked people.
    People,
    Servers,
    /// A friend, by key.
    Friend(String),
    /// A member as this community knows them.
    Member {
        community: String,
        pseudonym: String,
    },
    Community(String),
    /// A group, by id.
    Group(String),
    Settings,
    /// The profile in use on this client.
    Profile,
    FriendQr,
    Connection,
}

/// What a page shows.
#[derive(Debug, Clone, Default)]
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

    /// What follows is a panel of this name.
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

    /// Something that is so: what it is called, what it is now, and what
    /// that means where the value does not say it.
    pub fn fact(&mut self, name: &str, value: &str, means: Option<&str>) {
        self.entry(name, value, means.map(str::to_owned), Vec::new());
    }

    /// A row that runs `action`.
    fn action(&mut self, text: &str, action: Action, means: &str) {
        self.rows.push(Row {
            detail: Some(means.to_owned()),
            ..Row::new(Item::Run(action), text)
        });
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

    /// One of several values, the one in force marked. Choosing it asks the
    /// Host for it.
    fn option(&mut self, label: &str, means: Option<&str>, in_force: bool, request: IpcRequest) {
        let set = Choice::ask(label, request);
        self.entry(label, "", means.map(str::to_owned), vec![set]);
        if let Some(row) = self.rows.last_mut() {
            row.mark = Some(if in_force {
                Glyph::Selected
            } else {
                Glyph::Unselected
            });
        }
    }

    /// Something to do and what comes of it, or why the Host refuses it.
    fn operation(&mut self, label: &str, means: &str, refused: Option<&str>, does: Does) {
        let choice = match refused {
            Some(why) => Err(why.to_owned()),
            None => Ok(does),
        };
        let detail = refused.unwrap_or(means).to_owned();
        self.entry(label, "", Some(detail), vec![Choice::new(label, choice)]);
        if let Some(row) = self.rows.last_mut() {
            row.dim = refused.is_some();
        }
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
    /// The page whose tab it is shown in: itself, or the one it is a detail
    /// of.
    #[must_use]
    pub fn destination(&self) -> Self {
        match self {
            Self::FriendQr => Self::Profile,
            Self::People
            | Self::Servers
            | Self::Friend(_)
            | Self::Member { .. }
            | Self::Community(_)
            | Self::Group(_)
            | Self::Settings
            | Self::Profile
            | Self::Connection => self.clone(),
        }
    }

    /// What it is called before and whether or not it loads.
    #[must_use]
    pub const fn title(&self) -> &'static str {
        match self {
            Self::People => "People",
            Self::Servers => "Game servers",
            Self::Friend(_) | Self::Member { .. } => "Profile",
            Self::Community(_) => "Community",
            Self::Group(_) => "Group",
            Self::Settings => "Settings",
            Self::Profile => "Active profile",
            Self::FriendQr => "Friend link as QR code",
            Self::Connection => "Connection",
        }
    }

    /// Whether its tab is called by the name of who or what it is about.
    #[must_use]
    pub const fn is_of_someone(&self) -> bool {
        matches!(
            self,
            Self::Friend(_) | Self::Member { .. } | Self::Community(_) | Self::Group(_)
        )
    }

    /// What it shows without the Host, for one that is this client's own.
    #[must_use]
    pub fn local(&self) -> Option<Contents> {
        match self {
            Self::Settings => Some(own::settings()),
            Self::Connection => Some(Contents::titled(self.title())),
            Self::People
            | Self::Servers
            | Self::Friend(_)
            | Self::Member { .. }
            | Self::Community(_)
            | Self::Group(_)
            | Self::Profile
            | Self::FriendQr => None,
        }
    }

    /// Whether the Host has something to add to it.
    #[must_use]
    pub const fn asks_host(&self) -> bool {
        !matches!(self, Self::Settings)
    }

    /// Whether `event` changes what it shows, so that it is asked for again.
    #[must_use]
    pub fn changes_with(&self, event: &SubscriptionEvent) -> bool {
        match self {
            Self::People | Self::Profile | Self::FriendQr => matches!(
                event,
                SubscriptionEvent::Friend(_) | SubscriptionEvent::Presence(_)
            ),
            Self::Servers => matches!(
                event,
                SubscriptionEvent::System(SystemEvent::ServersViewChanged { .. })
            ),
            Self::Friend(key) => {
                matches!(
                    event,
                    SubscriptionEvent::Friend(_)
                        | SubscriptionEvent::System(SystemEvent::Infoview(..))
                ) || sets_timer_of(event, &ConversationRef::dm(key))
            }
            Self::Group(id) => match event {
                SubscriptionEvent::Friend(_) => true,
                SubscriptionEvent::GroupDm(
                    change @ (GroupDmEvent::Invited { .. }
                    | GroupDmEvent::Joined { .. }
                    | GroupDmEvent::Left { .. }
                    | GroupDmEvent::Renamed { .. }),
                ) => change.group_id() == id,
                event => sets_timer_of(event, &ConversationRef::group(id)),
            },
            Self::Member { .. } | Self::Community(_) => matches!(
                event,
                SubscriptionEvent::Governance(_) | SubscriptionEvent::Membership(_)
            ),
            Self::Settings => false,
            Self::Connection => matches!(event, SubscriptionEvent::Network(_)),
        }
    }

    /// Ask the Host for everything it shows.
    ///
    /// # Errors
    /// The Host refused, or did not answer.
    pub async fn load(&self, client: &DaemonClient) -> Result<Contents, ClientError> {
        match self {
            Self::People => friends::people(client).await,
            Self::Servers => servers::servers(client).await,
            Self::Friend(key) => friends::friend(client, key).await,
            Self::Member {
                community,
                pseudonym,
            } => community::member(client, community, pseudonym).await,
            Self::Community(anchor) => community::community(client, anchor).await,
            Self::Group(id) => group::group(client, id).await,
            Self::Settings => Ok(own::settings()),
            Self::Profile => own::profile(client).await,
            Self::FriendQr => own::friend_qr(client).await,
            Self::Connection => connection::load(client).await,
        }
    }
}

/// Whether `event` changes how long the messages of `conversation` stay.
fn sets_timer_of(event: &SubscriptionEvent, conversation: &ConversationRef) -> bool {
    matches!(
        event,
        SubscriptionEvent::ChannelMessage(ChannelMessageEvent::DisappearingTimerChanged {
            context,
            ..
        }) if ConversationRef::from(context) == *conversation
    )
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
    Does::Ask(Box::new(
        game::Launch {
            game_id,
            server,
            source,
        }
        .into(),
    ))
}

async fn infoview(
    client: &DaemonClient,
    subject: InfoviewSubject,
) -> Result<InfoviewView, ClientError> {
    client
        .ask(host::InfoviewGet {
            subject,
            window: TUI_WINDOW.to_owned(),
        })
        .await
}

/// The games played, when any was: an empty panel says nothing.
fn game_time(page: &mut Contents, client: &DaemonClient, totals: &[GameTotalView]) {
    if totals.is_empty() {
        return;
    }
    page.heading("Games played");
    for game in totals {
        let last = format!("Last played {}", ago(client, game.last_played));
        page.fact(
            &game.game_name,
            &format_uptime(game.total_secs),
            Some(&last),
        );
    }
}
