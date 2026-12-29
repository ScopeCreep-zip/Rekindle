//! The one request a bus client may not make of a Host that runs in the
//! desktop app: to stop the process, which is the app's and not only the
//! Host's. The session is nobody's: any client with the proof unlocks, any
//! client locks, and every frontend follows (`host::unlock`).

use rekindle_ipc::protocol::{IpcRequest, IpcResponse, NodeRequest};

use super::DaemonContext;
use rekindle_ipc::{Caller, ConnId};

/// The refusal for a bus client's `request` in the shell, or `None` when it
/// may run.
pub(crate) fn refusal(
    ctx: &DaemonContext,
    request: &IpcRequest,
    caller: &Caller,
) -> Option<IpcResponse> {
    let stops_the_app = matches!(request, IpcRequest::Node(NodeRequest::Shutdown(_)))
        && ctx.mode == crate::host::HostMode::Shell
        && caller.conn != ConnId::Shell;
    stops_the_app.then(|| {
        IpcResponse::error_with_remediation(
            409,
            "the Rekindle app is running, and stopping would close it",
            "quit the app from its tray menu",
        )
    })
}
