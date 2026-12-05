//! ConnectionHandle — per-connection public API given to the router factory.

use tokio::sync::mpsc;

use crate::v4::bulk::send::BulkSender;
use crate::v4::io::control_loop::lane::data::DataCommand;
use crate::v4::wire::capability::CapabilityBits;
use crate::v4::wire::clearance::Clearance;
use crate::v4::wire::outbound::OutboundSender;

/// Per-connection handle given to the router factory after handshake.
///
/// The factory uses this to construct a per-connection FrameRouter that
/// owns the outbound channels. When on_request fires, the router sends
/// DATAGRAM_REPLY through outbound_tx. When a large response is needed,
/// the router uses bulk_sender for rayon-parallel encryption.
#[derive(Clone)]
pub struct ConnectionHandle {
    /// Send control-plane frames (DATAGRAM_REPLY, events, lifecycle) to this client.
    /// Unbounded: replies to admitted requests must never be dropped.
    /// Memory bounded by max_pending_requests (admission control). A frame
    /// larger than its lane carries is refused at `send`.
    pub outbound_tx: OutboundSender,
    /// Send bulk data to this client via rayon parallel encryption.
    pub bulk_sender: BulkSender,
    /// Tier-aware streaming sender — routes to arena or inline automatically.
    #[cfg(target_os = "linux")]
    pub streaming_sender: Option<crate::v4::streaming::send::StreamingSender>,
    /// Connection metadata.
    pub conn_id: u64,
    pub session_id: uuid::Uuid,
    /// The peer's id: BLAKE3 of the static key Noise authenticated.
    pub peer_id: [u8; 32],
    /// The name the admission policy admitted the peer under, if any.
    pub principal: Option<std::sync::Arc<str>>,
    /// The peer process's kernel credentials, latched at connect.
    pub peer_credentials: crate::v4::socket::PeerCredentials,
    pub agreed_clearance: Clearance,
    pub active_capabilities: CapabilityBits,
    /// The connection's Data lane commands.
    pub(crate) data_command_tx: mpsc::Sender<DataCommand>,
}

impl ConnectionHandle {
    /// Abandon the peer's inbound transfer on `stream_id`: it ends as failed
    /// (`FrameRouter::on_bulk_failed`) and the peer is told
    /// (STREAM_NACK, `ReceiverAbandoned`), so it stops sending.
    ///
    /// # Errors
    ///
    /// `ConnectionClosed` when the connection's lanes have ended.
    pub async fn abandon_inbound(&self, stream_id: u8) -> Result<(), crate::v4::client::ClientError> {
        self.data_command_tx
            .send(DataCommand::AbandonInbound { stream_id })
            .await
            .map_err(|_| crate::v4::client::ClientError::ConnectionClosed)
    }
}
