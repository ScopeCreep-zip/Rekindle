//! Desktop voice frames use the transport's shared importer and dispatch deadline.

use std::sync::Arc;

use async_trait::async_trait;
use rekindle_transport::broadcast::node::TransportNode;
use rekindle_types::message::MessageClass;
use rekindle_voice::{VoiceError, VoiceFrameSender};

pub struct VeilidVoiceFrameSender(pub Arc<TransportNode>);

#[async_trait]
impl VoiceFrameSender for VeilidVoiceFrameSender {
    async fn send_voice_frame(&self, route_blob: &[u8], data: Vec<u8>) -> Result<(), VoiceError> {
        self.0
            .send_route_blob(route_blob, MessageClass::Voice, data)
            .await
            .map_err(|error| VoiceError::Transport(error.to_string()))
    }
}
