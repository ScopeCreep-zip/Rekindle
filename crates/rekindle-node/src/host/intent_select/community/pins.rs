//! The selection of a pin and search request (plans D3.3, E3.1).

use rekindle_ipc::protocol::community::pins;

use super::{
    channel_subject, community, DaemonContext, Escalation, IntentKind, PinRequest, Refusal,
    Reversibility, Selection, Subject,
};
use rekindle_types::intent::AttachmentFacts;

/// `selection` for the pin and search requests.
pub(super) fn selection(
    ctx: &DaemonContext,
    request: &PinRequest,
    s: &mut Selection,
) -> Result<(), Refusal> {
    match request {
        PinRequest::MessagePin(pins::MessagePin {
            community: target,
            channel_id: channel,
            ..
        })
        | PinRequest::MessageUnpin(pins::MessageUnpin {
            community: target,
            channel_id: channel,
            ..
        }) => {
            channel_subject(ctx, target, channel, s)?;
            if matches!(request, PinRequest::MessagePin(_)) {
                s.reversibility = Reversibility::ReversibleByInverse(IntentKind::UnpinMessage);
            }
            if matches!(request, PinRequest::MessageUnpin(_)) {
                s.reversibility = Reversibility::ReversibleByInverse(IntentKind::PinMessage);
            }
        }
        PinRequest::AttachmentPin(pins::AttachmentPin {
            community: target, ..
        }) => {
            let (id, name) = community(ctx, target)?;

            s.subject = Subject::Community { id, name };
        }
        PinRequest::AttachmentUpload(pins::AttachmentUpload {
            community: target,
            channel_id: channel,
            path,
        }) => {
            let path = std::path::Path::new(path);
            crate::host::adapters::files::ops::upload_source(path)
                .map_err(|e| Refusal::new(400, format!("upload attachment: {e}")))?;
            let size_bytes = std::fs::symlink_metadata(path)
                .map_err(|e| Refusal::new(400, format!("upload attachment: {e}")))?
                .len();
            channel_subject(ctx, target, channel, s)?;
            s.escalations.push(Escalation::Attachment(AttachmentFacts {
                file_name: path
                    .file_name()
                    .map_or_default(|n| n.to_string_lossy().into_owned()),
                size_bytes,
                metadata_removed: false,
            }));
        }
        PinRequest::AttachmentDownload(pins::AttachmentDownload {
            community: target,
            channel_id: channel,
            ..
        })
        | PinRequest::VoiceMessageSend(pins::VoiceMessageSend {
            community: target,
            channel_id: channel,
            ..
        }) => channel_subject(ctx, target, channel, s)?,
        _ => {}
    }
    Ok(())
}
