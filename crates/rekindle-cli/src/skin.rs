//! `rekindle skin …` (plan E7.7.2), one request each.

use rekindle_ipc::protocol::{skin, IpcRequest};

use crate::cli::SkinCmd;

/// The request `cmd` sends.
pub fn request(cmd: &SkinCmd) -> anyhow::Result<IpcRequest> {
    Ok(match cmd {
        SkinCmd::List => IpcRequest::from(skin::List),
        SkinCmd::Import { file } => IpcRequest::from(skin::Import {
            bytes: std::fs::read(file)
                .map_err(|e| anyhow::anyhow!("{} unreadable: {e}", file.display()))?,
        }),
        SkinCmd::Select { id } => IpcRequest::from(skin::Select { id: id.clone() }),
        SkinCmd::Remove { id } => IpcRequest::from(skin::Remove { id: id.clone() }),
        SkinCmd::SetLogin { id } => IpcRequest::from(skin::SetLogin { id: id.clone() }),
        SkinCmd::Keep { id, revert } => IpcRequest::from(skin::Keep {
            id: id.clone(),
            keep: !revert,
        }),
    })
}
