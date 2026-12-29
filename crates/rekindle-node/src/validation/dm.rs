//! Direct messages (plan E2.3).

use rekindle_ipc::protocol::{dm, DmRequest, IpcResponse};

use super::{message_body, opt, page, public_key, Checked};

/// A message's client id: a hyphenated UUID.
pub(super) fn client_id(id: &str) -> Checked {
    if id.len() == 36 && uuid::Uuid::parse_str(id).is_ok() {
        Ok(())
    } else {
        Err(IpcResponse::error(400, "invalid message id: want a UUID"))
    }
}

/// Check a direct-message request.
pub(super) fn check(request: &DmRequest) -> Checked {
    match request {
        DmRequest::Send(dm::Send {
            peer_key,
            body,
            reply_to,
            draft: _,
        }) => {
            public_key(peer_key, "peer key")?;
            opt(reply_to.as_deref(), client_id)?;
            message_body(body)
        }
        DmRequest::Typing(dm::Typing {
            peer_key,
            typing: _,
        }) => public_key(peer_key, "peer key"),
        DmRequest::Inbox(dm::Inbox { peer_key, limit }) => {
            opt(peer_key.as_deref(), |key| public_key(key, "peer key"))?;
            page(*limit)
        }
        DmRequest::History(dm::History {
            peer_key,
            limit,
            before: _,
        }) => {
            public_key(peer_key, "peer key")?;
            page(*limit)
        }
    }
}
