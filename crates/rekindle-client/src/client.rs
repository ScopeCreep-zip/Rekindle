//! The frontend's connection to `rekindled` over the Noise IK bus.
//!
//! Two consumption modes:
//! - **one-shot**: [`DaemonClient::request_ok`] per command;
//! - **streaming**: [`DaemonClient::subscribe_all`], then the typed events
//!   from [`DaemonClient::take_event_receiver`] (the TUI, and the CLI's
//!   `watch` commands).

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::mpsc;

use rekindle_ipc::client::BusClient;
use rekindle_ipc::message::{fresh_id, NodeTime, SecurityLevel};
use rekindle_ipc::protocol::{
    friend, CommunityRequest, DmRequest, FriendRequest, GroupCallRequest, GroupDmRequest,
    IdentityRequest, IpcRequest, IpcResponse, NodeRequest, OutboxRequest, Request,
};
use rekindle_ipc::protocol::{ChannelMessageRequest, LifecycleRequest};
use rekindle_ipc::IpcError;
use rekindle_types::intent::{IntentId, IntentProof, Reversibility};
use rekindle_types::subscription_events::{Cursor, StreamFrame, SubscriptionFilter};

use crate::ClientError;

/// Default request timeout.
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(5);
/// Timeout for requests that wait on Veilid network I/O.
const LONG_TIMEOUT: Duration = rekindle_types::config::NETWORK_COMMAND_DEADLINE;

/// A request that ran: its answer, and for an intent how it can be taken
/// back.
#[derive(Debug, Clone)]
pub struct Ran {
    pub data: serde_json::Value,
    pub reversibility: Option<Reversibility>,
    /// How to take the action back while the offer lasts (`IpcRequest::Undo`).
    pub undo: Option<rekindle_types::intent::UndoOffer>,
}

/// A connection to the daemon.
pub struct DaemonClient {
    client: Arc<BusClient>,
    /// The host's stream frames, taken once by a streaming consumer.
    event_rx: parking_lot::Mutex<Option<mpsc::Receiver<StreamFrame>>>,
}

/// The key file name every frontend of this user connects with.
const CLIENT_KEY_NAME: &str = "client";

impl DaemonClient {
    /// Connect to a running daemon.
    ///
    /// # Errors
    /// [`ClientError::NotRunning`] when nothing serves the socket; otherwise
    /// the bus key or the handshake failed.
    pub async fn connect() -> Result<Self, ClientError> {
        let keypair = rekindle_ipc::noise_keys::load_or_create_agent_keypair(CLIENT_KEY_NAME)
            .await
            .map_err(ClientError::Ipc)?;
        Self::connect_with_keypair(&keypair).await
    }

    /// Connect with an explicitly selected automation credential, never the human key.
    ///
    /// # Errors
    /// The credential does not exist, is invalid, or the connection fails.
    pub async fn connect_agent(name: &str) -> Result<Self, ClientError> {
        let stem = agent_key_name(name)?;
        let keypair = rekindle_ipc::noise_keys::load_agent_keypair(&stem)
            .await
            .map_err(ClientError::Ipc)?;
        Self::connect_with_keypair(&keypair).await
    }

    async fn connect_with_keypair(
        keypair: &rekindle_ipc::noise_keys::ZeroizingKeypair,
    ) -> Result<Self, ClientError> {
        let socket =
            rekindle_ipc::socket_path().map_err(|e| ClientError::Connect(e.to_string()))?;
        if !socket.exists() {
            return Err(ClientError::NotRunning { socket });
        }
        let client = BusClient::connect_with_retry(
            fresh_id(),
            &socket,
            // Read at each attempt: a daemon that starts between two
            // attempts publishes a new key.
            rekindle_ipc::noise_keys::read_bus_public_key,
            keypair.as_inner(),
            3,
            Duration::from_millis(500),
        )
        .await
        .map_err(|e| Self::not_connected(e, socket.clone()))?;
        Ok(Self::from_bus(client))
    }

    /// Why no connection was made to `socket`. A socket file nobody serves
    /// is refused by the system: the daemon that made it is gone, so a
    /// frontend may start another, which replaces the file.
    fn not_connected(error: IpcError, socket: std::path::PathBuf) -> ClientError {
        use std::io::ErrorKind::{ConnectionRefused, NotFound};
        match error {
            IpcError::BuildMismatch { client, host } => ClientError::BuildMismatch { client, host },
            IpcError::SocketBind { source, .. }
                if matches!(source.kind(), ConnectionRefused | NotFound) =>
            {
                ClientError::NotRunning { socket }
            }
            other => ClientError::Connect(other.to_string()),
        }
    }

    /// Wrap a bus connection that already completed its handshake.
    ///
    /// [`DaemonClient::connect`] finds the user's daemon and key; this is the
    /// seam a frontend's tests use to run over a bus they serve themselves
    /// (a `BusServer` on a temporary socket), with no daemon.
    #[must_use]
    pub fn from_bus(mut client: BusClient) -> Self {
        let event_rx = client.take_event_receiver();
        Self {
            client: Arc::new(client),
            event_rx: parking_lot::Mutex::new(event_rx),
        }
    }

    /// The node's time now, in epoch milliseconds; `None` until its first
    /// answer. Every age, date and deadline a frontend shows is counted from
    /// this, never from the frontend's own clock.
    #[must_use]
    pub fn now_ms(&self) -> Option<u64> {
        self.client.now().map(|now| now.wall_ms)
    }

    /// The node's time, for who needs it after this connection ends too.
    #[must_use]
    pub fn node_time(&self) -> Arc<NodeTime> {
        self.client.node_time()
    }

    /// Take the host's stream frames. Returns `None` after the first call.
    pub fn take_event_receiver(&self) -> Option<mpsc::Receiver<StreamFrame>> {
        self.event_rx.lock().take()
    }

    /// Subscribe this connection to every event category, from `from` (the
    /// last cursor processed; `None` for live events only).
    ///
    /// # Errors
    /// The request failed or the daemon refused it.
    pub async fn subscribe_all(&self, from: Option<Cursor>) -> Result<(), ClientError> {
        self.subscribe(vec![SubscriptionFilter::all()], from).await
    }

    /// Subscribe this connection to the events matching `filters`, from
    /// `from` (plan D3.2: replay, then `Resumed`, or `InvalidSession`).
    ///
    /// # Errors
    /// The request failed or the daemon refused it.
    pub async fn subscribe(
        &self,
        filters: Vec<SubscriptionFilter>,
        from: Option<Cursor>,
    ) -> Result<(), ClientError> {
        self.request_ok(IpcRequest::Subscribe { filters, from })
            .await
            .map(drop)
    }

    /// Send a request and return the daemon's response.
    ///
    /// # Errors
    /// Timeout, a dropped connection, or another bus failure.
    pub async fn request(&self, request: IpcRequest) -> Result<IpcResponse, ClientError> {
        let timeout = request_timeout(&request);
        let name = request.name();
        self.client
            .request(request, SecurityLevel::Open, timeout)
            .await
            .map_err(|e| match e {
                IpcError::RequestTimeout { .. } => ClientError::Timeout {
                    secs: timeout.as_secs(),
                },
                IpcError::ConnectionClosed | IpcError::OutboundClosed => {
                    ClientError::ConnectionLost { request: name }
                }
                other => ClientError::Ipc(other),
            })
    }

    /// Send a request and unwrap a successful answer.
    ///
    /// # Errors
    /// As [`Self::request_outcome`].
    pub async fn request_ok(&self, request: IpcRequest) -> Result<serde_json::Value, ClientError> {
        self.request_outcome(request).await.map(|ran| ran.data)
    }

    /// Send `request` and read its answer. The answer's type is the
    /// request's own ([`Request::Answer`]), so it cannot be read as another.
    ///
    /// # Errors
    /// As [`Self::request_outcome`], and [`ClientError::Protocol`] when this
    /// client and the Host were built from different sources.
    pub async fn ask<R: Request>(&self, request: R) -> Result<R::Answer, ClientError> {
        let answer = self.request_ok(request.into()).await?;
        serde_json::from_value(answer)
            .map_err(|_| ClientError::Protocol("an answer from Rekindle cannot be read"))
    }

    /// Send a request that is not yet a type with an answer of its own,
    /// and read its answer as the `T` the caller names. Nothing checks that
    /// `T` is what the Host answers: each caller moves to [`Self::ask`] as
    /// its request's domain is declared the way the friend requests are,
    /// and this goes with the last one.
    ///
    /// # Errors
    /// As [`Self::request_outcome`], and [`ClientError::Protocol`] when the
    /// answer is not a `T`.
    pub async fn ask_as<T: serde::de::DeserializeOwned>(
        &self,
        request: IpcRequest,
    ) -> Result<T, ClientError> {
        let answer = self.request_ok(request).await?;
        serde_json::from_value(answer)
            .map_err(|_| ClientError::Protocol("an answer from Rekindle cannot be read"))
    }

    /// Send a request and unwrap a successful answer with how it can be
    /// taken back (plan D3.3).
    ///
    /// # Errors
    /// As [`Self::request`], plus [`ClientError::Daemon`] for an error
    /// answer and [`ClientError::IntentRequired`] when the host's gate holds
    /// the request for review: render it, then [`Self::commit_intent`].
    pub async fn request_outcome(&self, request: IpcRequest) -> Result<Ran, ClientError> {
        match self.request(request).await? {
            IpcResponse::Ok {
                data,
                reversibility,
                undo,
            } => Ok(Ran {
                data,
                reversibility,
                undo,
            }),
            IpcResponse::IntentRequired(review) => {
                Err(ClientError::IntentRequired(Box::new(review)))
            }
            IpcResponse::Error {
                code,
                message,
                remediation,
            } => Err(ClientError::Daemon {
                code,
                message,
                remediation,
            }),
        }
    }

    /// Commit a held action with `proof` (plan D3.3). A changed fact is
    /// answered with a fresh review ([`ClientError::IntentRequired`]).
    ///
    /// # Errors
    /// As [`Self::request_outcome`]; a wrong proof is a daemon error and the
    /// action stays held.
    pub async fn commit_intent(
        &self,
        intent_id: IntentId,
        proof: IntentProof,
    ) -> Result<Ran, ClientError> {
        self.request_outcome(IpcRequest::IntentCommit { intent_id, proof })
            .await
    }

    /// Drop a held action.
    ///
    /// # Errors
    /// As [`Self::request_outcome`].
    pub async fn cancel_intent(&self, intent_id: IntentId) -> Result<(), ClientError> {
        self.request_ok(IpcRequest::IntentCancel { intent_id })
            .await
            .map(drop)
    }

    /// Close the connection, flushing anything still queued.
    pub async fn shutdown(self) {
        match Arc::try_unwrap(self.client) {
            Ok(client) => client.shutdown().await,
            Err(shared) => {
                tracing::debug!(
                    refs = Arc::strong_count(&shared),
                    "client shutdown with outstanding refs — dropping"
                );
            }
        }
    }
}

/// Credential namespace reserved for automation, separate from the human client.
///
/// # Errors
/// The supplied name is empty or contains characters unsuitable for a key filename.
pub fn agent_key_name(name: &str) -> Result<String, ClientError> {
    rekindle_ipc::noise_keys::validate_agent_name(name).map_err(ClientError::Ipc)?;
    Ok(format!("agent-{name}"))
}

fn request_timeout(request: &IpcRequest) -> Duration {
    match request {
        // Argon2id, the teardown's writes, or the whole root's files.
        IpcRequest::Identity(
            IdentityRequest::Create(_)
            | IdentityRequest::Rotate(_)
            | IdentityRequest::Export(_)
            | IdentityRequest::Import(_)
            | IdentityRequest::Delete(_)
            | IdentityRequest::Logout(_)
            | IdentityRequest::Unlock(_),
        )
        | IpcRequest::Node(NodeRequest::Wipe(_))
        | IpcRequest::QuickWipe(_)
        | IpcRequest::IntentCommit { .. }
        | IpcRequest::Friend(
            FriendRequest::AddFromCode(friend::AddFromCode { .. })
            | FriendRequest::Accept(friend::Accept { .. })
            | FriendRequest::RetryHandshake(friend::RetryHandshake { .. }),
        )
        | IpcRequest::Dm(DmRequest::Send(_) | DmRequest::Inbox(_))
        | IpcRequest::Outbox(OutboxRequest::Retry(_))
        | IpcRequest::GroupDm(
            GroupDmRequest::Create(_) | GroupDmRequest::Accept(_) | GroupDmRequest::Send(_),
        )
        | IpcRequest::GroupCall(
            GroupCallRequest::Join { .. }
            | GroupCallRequest::Decline { .. }
            | GroupCallRequest::End { .. },
        ) => LONG_TIMEOUT,
        IpcRequest::Community(request) if !community_local_read(request) => LONG_TIMEOUT,
        _ => DEFAULT_TIMEOUT,
    }
}

/// A community request answered from local state alone. Every other one
/// waits on the network: a governance write answers once its op landed on
/// our member record, up to the Host's `NETWORK_ANSWER_DEADLINE` (plan
/// E3.2 S6b), and a send, a fetch or an upload waits on Veilid.
fn community_local_read(request: &CommunityRequest) -> bool {
    use rekindle_ipc::protocol::{
        ActivityRequest, AuditRequest, ChannelRequest, ExpressionRequest, MemberRequest,
        PinRequest, RichRequest, SettingsRequest,
    };
    matches!(
        request,
        CommunityRequest::Lifecycle(
            LifecycleRequest::CommunityList
                | LifecycleRequest::CommunityViews
                | LifecycleRequest::CommunityMembers { .. }
                | LifecycleRequest::CommunityInfo { .. }
                | LifecycleRequest::CommunityPendingMembers { .. }
                | LifecycleRequest::InviteList { .. }
        ) | CommunityRequest::Settings(
            SettingsRequest::CommunityAvatarGet { .. }
                | SettingsRequest::CommunityPolicyGet { .. }
                | SettingsRequest::OnboardingConfigGet { .. }
                | SettingsRequest::WelcomeScreenGet { .. }
        ) | CommunityRequest::Channels(ChannelRequest::ChannelList { .. })
            | CommunityRequest::Messages(
                ChannelMessageRequest::ChannelTyping { .. }
                    | ChannelMessageRequest::ChannelSetActive { .. }
                    | ChannelMessageRequest::MekList { .. }
            )
            | CommunityRequest::Unread(_)
            | CommunityRequest::Audit(
                AuditRequest::AuditLog { .. } | AuditRequest::NotificationDefaultGet { .. }
            )
            | CommunityRequest::Activities(
                ActivityRequest::EventList { .. }
                    | ActivityRequest::EventAttendees { .. }
                    | ActivityRequest::GameServerList { .. }
            )
            | CommunityRequest::Members(
                MemberRequest::RoleList { .. }
                    | MemberRequest::MemberBlockList { .. }
                    | MemberRequest::BanList { .. }
                    | MemberRequest::AutomodRules { .. }
                    | MemberRequest::ModReportList { .. }
            )
            | CommunityRequest::Pins(
                PinRequest::ChannelPins { .. }
                    | PinRequest::AttachmentInfo { .. }
                    | PinRequest::MessageSearch { .. }
            )
            | CommunityRequest::Rich(
                RichRequest::ThreadList { .. }
                    | RichRequest::ThreadListActive { .. }
                    | RichRequest::ThreadMessages { .. }
                    | RichRequest::PollResults { .. }
            )
            | CommunityRequest::Expressions(ExpressionRequest::Expressions { .. })
    )
}

#[cfg(test)]
#[path = "client_timeout_tests.rs"]
mod timeout_tests;

#[cfg(test)]
#[path = "disconnect_tests.rs"]
mod disconnect_tests;

#[cfg(all(test, unix))]
#[path = "client_socket_tests.rs"]
mod socket_tests;
