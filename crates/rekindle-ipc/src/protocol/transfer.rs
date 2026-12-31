//! The file transfers (plan E7.2 G12, SK2-G design §4), carried as
//! `IpcRequest::Transfer`: the Downloads view's list, and Start (resume),
//! Stop (pause), Open (reveal, never execute) and Remove of one transfer,
//! keyed by its attachment id. No agent sends one: each names, writes,
//! reveals or deletes a local file, which is the user's own.

use rekindle_types::dto::skin_run::SkinRun;
use rekindle_types::dto::transfer::{TransferReveal, TransferRow, TransferTarget};

use super::request::{domain, request};

request! {
    /// Every transfer, newest first.
    #[derive(Debug)]
    List,
    "TransferList", Query, Authenticated, None => Vec<TransferRow>
}

request! {
    /// Resume a paused or failed download from its checkpoint, or start
    /// a never-fetched attachment of `target`: without `dest` the Host
    /// answers `SkinRun::Shell(ShellOp::ChooseDownloadDest)`, the shell
    /// asks the user where to save (the native save dialog
    /// `download_attachment` uses), then sends this again with `dest`.
    /// The answer is `None` once the download has finished.
    Start {
        attachment_id: String,
        #[serde(with = "rekindle_types::wire_json")]
        target: TransferTarget,
        dest: Option<String>,
    },
    "TransferStart", Write, Authenticated, None => Option<SkinRun>
}

/// A destination is a local path (it names the OS user): only whether one
/// was given is logged.
impl std::fmt::Debug for Start {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Start")
            .field("attachment_id", &self.attachment_id)
            .field("dest", &self.dest.is_some())
            .finish_non_exhaustive()
    }
}

request! {
    /// Pause a running download; its held chunks stay cached.
    #[derive(Debug)]
    Stop { attachment_id: String },
    "TransferStop", Write, Authenticated, None => ()
}

request! {
    /// The finished file to reveal in the OS file manager; never opened or
    /// executed.
    #[derive(Debug)]
    Open { attachment_id: String },
    "TransferOpen", Query, Authenticated, None => TransferReveal
}

request! {
    /// Forget a transfer (stopping it first); `delete_file` also deletes
    /// the saved file.
    #[derive(Debug)]
    Remove { attachment_id: String, delete_file: bool },
    "TransferRemove", Write, Authenticated, None => ()
}

domain! {
    /// A transfer request. The order is the wire: a request is added at the
    /// end.
    TransferRequest in Transfer { List, Start, Stop, Open, Remove }
}

impl TransferRequest {
    /// The transfer's attachment id, when the request names one.
    #[must_use]
    pub fn attachment_id(&self) -> Option<&str> {
        match self {
            Self::List(_) => None,
            Self::Start(Start { attachment_id, .. })
            | Self::Stop(Stop { attachment_id })
            | Self::Open(Open { attachment_id })
            | Self::Remove(Remove { attachment_id, .. }) => Some(attachment_id),
        }
    }
}
