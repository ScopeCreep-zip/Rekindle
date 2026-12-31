//! A channel's pins, the community's attachment pins and the search of the
//! stored messages (plan E3.1 E3b).

use rekindle_ipc::protocol::community::pins::{
    AttachmentPin, ChannelPins, MessagePin, MessageSearch, MessageUnpin,
};
use rekindle_ipc::protocol::{Answer, Handle};

use super::Communities;
use crate::daemon::dispatch::runtime_refused;

impl Handle<ChannelPins> for Communities<'_> {
    async fn handle(&self, r: ChannelPins) -> Answer<ChannelPins> {
        let community = self.anchor(&r.community)?;
        self.governance()
            .channel_pins(&community, &r.channel_id)
            .await
            .map_err(|e| runtime_refused(&e, "channel pins"))
    }
}

impl Handle<MessagePin> for Communities<'_> {
    async fn handle(&self, r: MessagePin) -> Answer<MessagePin> {
        let community = self.anchor(&r.community)?;
        self.governance()
            .pin_message(&community, &r.channel_id, &r.message_id)
            .await
            .map_err(|e| runtime_refused(&e, "pin message"))
    }
}

impl Handle<MessageUnpin> for Communities<'_> {
    async fn handle(&self, r: MessageUnpin) -> Answer<MessageUnpin> {
        let community = self.anchor(&r.community)?;
        self.governance()
            .unpin_message(&community, &r.channel_id, &r.message_id)
            .await
            .map_err(|e| runtime_refused(&e, "unpin message"))
    }
}

impl Handle<AttachmentPin> for Communities<'_> {
    async fn handle(&self, r: AttachmentPin) -> Answer<AttachmentPin> {
        let community = self.anchor(&r.community)?;
        self.governance()
            .pin_attachment(&community, &r.attachment_id, r.pinned)
            .await
            .map_err(|e| runtime_refused(&e, "pin attachment"))
    }
}

impl Handle<MessageSearch> for Communities<'_> {
    async fn handle(&self, r: MessageSearch) -> Answer<MessageSearch> {
        self.governance()
            .search_messages(r.request)
            .await
            .map_err(|e| runtime_refused(&e, "message search"))
    }
}
