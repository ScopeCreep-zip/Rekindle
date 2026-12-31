//! A channel's attachments and voice messages (plan E3.1 E3d), answered by
//! the Host's files adapter on both hosts: an upload of the file the shell
//! picked, a download to the place it chose, an attachment's record, and a
//! voice message's send and audio. The paths are the shell's; an agent
//! never reaches here with one (its requests' `AGENT` is `None`).

use std::path::Path;

use rekindle_files::FilesError;
use rekindle_ipc::protocol::community::pins::{
    AttachmentDownload, AttachmentInfo, AttachmentUpload, VoiceMessageAudio, VoiceMessageSend,
};
use rekindle_ipc::protocol::{Answer, Handle, Refusal};
use rekindle_types::dto::transfer::TransferTarget;

use super::Communities;
use crate::daemon::dispatch::transfers::ended;
use crate::host::adapters::files::HostFiles;
use crate::host::transfers;

/// `e`, which stopped `what`, as the request's refusal.
pub(in crate::daemon::dispatch) fn refused(e: &FilesError, what: &str) -> Refusal {
    let code = match e {
        FilesError::FileTooLarge { .. }
        | FilesError::InvalidInput(_)
        | FilesError::InvalidAttachmentId(_)
        | FilesError::Slowmode { .. } => 400,
        FilesError::PermissionDenied(_) => 403,
        FilesError::NotFound(_) => 404,
        FilesError::IdentityNotLoaded | FilesError::MekUnavailable { .. } => 423,
        _ => 500,
    };
    Refusal::new(code, format!("{what}: {e}"))
}

impl Communities<'_> {
    fn files(&self) -> HostFiles {
        HostFiles::new(self.governance())
    }
}

impl Handle<AttachmentUpload> for Communities<'_> {
    async fn handle(&self, r: AttachmentUpload) -> Answer<AttachmentUpload> {
        let community = self.anchor(&r.community)?;
        self.files()
            .upload(&community, &r.channel_id, Path::new(&r.path))
            .await
            .map_err(|e| refused(&e, "upload attachment"))
    }
}

/// A transfer (plan E7.2 G12): Stop pauses it, Start resumes it.
impl Handle<AttachmentDownload> for Communities<'_> {
    async fn handle(&self, r: AttachmentDownload) -> Answer<AttachmentDownload> {
        let target = TransferTarget::Channel {
            community: self.anchor(&r.community)?,
            channel_id: r.channel_id,
        };
        ended(
            transfers::download(self.ctx, target, &r.attachment_id, r.path.into()).await,
            "download attachment",
        )
    }
}

impl Handle<AttachmentInfo> for Communities<'_> {
    async fn handle(&self, r: AttachmentInfo) -> Answer<AttachmentInfo> {
        self.anchor(&r.community)?;
        self.files()
            .info(&r.channel_id, &r.attachment_id)
            .await
            .map_err(|e| refused(&e, "attachment info"))
    }
}

impl Handle<VoiceMessageSend> for Communities<'_> {
    async fn handle(&self, r: VoiceMessageSend) -> Answer<VoiceMessageSend> {
        let community = self.anchor(&r.community)?;
        self.files()
            .voice(&community, &r.channel_id, &r.pcm)
            .await
            .map_err(|e| refused(&e, "send voice message"))
    }
}

impl Handle<VoiceMessageAudio> for Communities<'_> {
    async fn handle(&self, r: VoiceMessageAudio) -> Answer<VoiceMessageAudio> {
        let community = self.anchor(&r.community)?;
        self.files()
            .voice_audio(&community, &r.channel_id, &r.attachment_id)
            .await
            .map_err(|e| refused(&e, "voice message audio"))
    }
}
