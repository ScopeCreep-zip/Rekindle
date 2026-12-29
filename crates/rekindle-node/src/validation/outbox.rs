//! The outbox's retry and discard (plan E2.5).

use rekindle_ipc::protocol::{outbox, IpcResponse, OutboxRequest};

use super::Checked;

/// The longest outbox client id (`unfriended:` and a 64-hex key).
const MAX_CLIENT_ID: usize = 96;

/// An outbox row's client id: a direct message's UUID, or a handshake row's
/// `<kind>:<hex>` / `unfriended:<key>`, at most [`MAX_CLIENT_ID`] bytes of
/// `[A-Za-z0-9:_-]`.
fn client_id(id: &str) -> Checked {
    let shaped = !id.is_empty()
        && id.len() <= MAX_CLIENT_ID
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'_' | b'-'));
    if shaped {
        Ok(())
    } else {
        Err(IpcResponse::error(
            400,
            "invalid client id: not an outbox client id",
        ))
    }
}

/// Check an outbox request.
pub(super) fn check(request: &OutboxRequest) -> Checked {
    match request {
        OutboxRequest::Retry(outbox::Retry { client_id: id })
        | OutboxRequest::Discard(outbox::Discard { client_id: id }) => client_id(id),
    }
}
