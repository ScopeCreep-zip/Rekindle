//! The disappearing-message timer (plan E7.1): a friend's key or a group's
//! id, and a timer of at most four weeks (Signal's presets or a custom
//! value).

use rekindle_ipc::protocol::{disappearing, DisappearingRequest, IpcResponse};

use super::group_dm::group_id;
use super::{public_key, Checked};

/// The conversation a timer is on: a group's 32-hex id, else a friend's key.
fn conversation(id: &str) -> Checked {
    if id.len() == 32 {
        group_id(id)
    } else {
        public_key(id, "conversation")
    }
}

/// Check a timer request.
pub(super) fn check(request: &DisappearingRequest) -> Checked {
    match request {
        DisappearingRequest::Set(disappearing::Set {
            conversation: id,
            seconds,
        }) => {
            if !rekindle_types::disappearing::valid(*seconds) {
                return Err(IpcResponse::error(400, "the timer is at most four weeks"));
            }
            conversation(id)
        }
        DisappearingRequest::Get(disappearing::Get { conversation: id }) => conversation(id),
    }
}
