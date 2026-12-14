use rekindle_ipc::protocol::IpcResponse;

use super::Checked;

pub(super) fn check(request: &rekindle_ipc::protocol::GroupCallRequest) -> Checked {
    use rekindle_ipc::protocol::GroupCallRequest;
    use rekindle_types::key_format;
    match request {
        GroupCallRequest::Start {
            group_id, invitees, ..
        } => {
            let valid_group = hex::decode(group_id)
                .is_ok_and(|bytes| bytes.len() == 16 && hex::encode(bytes) == *group_id);
            if !valid_group {
                return Err(IpcResponse::error(400, "invalid group"));
            }
            if invitees
                .iter()
                .any(|peer| key_format::public_key_hex(peer).is_err())
            {
                return Err(IpcResponse::error(400, "invalid group participant"));
            }
            Ok(())
        }
        GroupCallRequest::Join { call_id }
        | GroupCallRequest::Decline { call_id }
        | GroupCallRequest::End { call_id }
        | GroupCallRequest::Status { call_id } => key_format::call_id(call_id)
            .map(drop)
            .map_err(|_| IpcResponse::error(400, "invalid call")),
        GroupCallRequest::MuteCaller { peer, .. } => key_format::public_key_hex(peer)
            .map(drop)
            .map_err(|_| IpcResponse::error(400, "invalid caller")),
    }
}
