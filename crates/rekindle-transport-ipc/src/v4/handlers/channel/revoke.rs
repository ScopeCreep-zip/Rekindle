//! CHANNEL_REVOKE handler — revoke subscriptions, transfers, content hashes.
//!
//! Subscription revocation (artifact_kind 0x02) is processed immediately
//! on the Control lane which owns SubscriptionRegistry.
//!
//! TransferId revocation (0x03) and content hash revocation (0x04) are
//! forwarded to the Data lane via `data_command_tx`. The Data lane applies
//! them to ResumeRegistry and dedup caches in its select! loop.
//!
//! Revocation is a session-integrity operation. If the revocation cannot
//! reach the Data lane, the stale entry persists — an attacker who
//! captured a transfer_id before revocation can resume it after. The
//! handler returns Err(HandlerError) to terminate the session on failure.

use crate::v4::codec::channel::revoke as codec;
use crate::v4::handlers::channel::subscribe::SubscriptionRegistry;
use crate::v4::handlers::HandlerError;
use crate::v4::io::control_loop::lane::data::DataCommand;

pub fn handle(
    subscriptions: &mut SubscriptionRegistry,
    data_command_tx: &tokio::sync::mpsc::Sender<DataCommand>,
    payload: &[u8],
) -> Result<(), HandlerError> {
    let revoke = codec::decode(payload)?;

    match revoke.artifact_kind {
        0x02 => {
            subscriptions.remove(&revoke.artifact_uuid());
        }
        0x03 => {
            let transfer_id = revoke.artifact_uuid();
            if data_command_tx.try_send(DataCommand::RevokeResume(transfer_id)).is_err() {
                tracing::error!(%transfer_id, "revoke: Data lane command queue full — resume revocation lost, session must terminate");
                return Err(HandlerError::QueueFull { queue: "data command" });
            }
        }
        0x04 => {
            if data_command_tx.try_send(DataCommand::RevokeContentHash(revoke.artifact_id)).is_err() {
                tracing::error!("revoke: Data lane command queue full — content hash revocation lost, session must terminate");
                return Err(HandlerError::QueueFull { queue: "data command" });
            }
        }
        unknown => {
            tracing::warn!(
                artifact_kind = unknown,
                "revoke: unknown artifact_kind — peer may be using a newer protocol version"
            );
        }
    }

    Ok(())
}
