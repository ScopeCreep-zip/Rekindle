//! A community's channel keys: those we hold, a rotation, and asking for one
//! we miss.

use std::future::{ready, Future};

use rekindle_codec::community::envelope::{CommunityEnvelope, ControlPayload};
use rekindle_ipc::protocol::community::messages::{MekList, MekRequest, MekRotate};
use rekindle_ipc::protocol::{Answer, Handle, Refusal};
use rekindle_types::channel_keys::KeyScope;

use super::Communities;
use crate::daemon::mek_rotation::MekRotationRequest;

impl Handle<MekList> for Communities<'_> {
    fn handle(&self, r: MekList) -> impl Future<Output = Answer<MekList>> + Send {
        ready(
            self.anchor(&r.community)
                .map(|community| self.ctx.mek_cache.read().snapshot(&community)),
        )
    }
}

/// Queued, not performed: a rotation seals the new key to one recipient
/// after another on the rotation worker, so an answer that waited for it
/// would wait for the slowest peer. `CryptoEvent::MekRotated` tells its
/// outcome, as for a rotation a departure starts.
impl Handle<MekRotate> for Communities<'_> {
    fn handle(&self, r: MekRotate) -> impl Future<Output = Answer<MekRotate>> + Send {
        ready(self.anchor(&r.community).and_then(|community| {
            // A channel's 32-hex id, or empty for the community key.
            let scope = KeyScope::from_wire(Some(&r.channel)).ok_or_else(|| {
                Refusal::new(
                    400,
                    "channel must be a 32-hex channel id, or empty for the community key",
                )
            })?;
            self.ctx
                .mek_rotation_tx
                .send(MekRotationRequest::manual(&community, scope))
                .map_err(|_| Refusal::new(500, "MEK rotation worker is not running"))
        }))
    }
}

/// Broadcast to the community. `cascade_index: 0` addresses the top-rank
/// responder (§A3/P1.3), the only peer that replies.
impl Handle<MekRequest> for Communities<'_> {
    fn handle(&self, r: MekRequest) -> impl Future<Output = Answer<MekRequest>> + Send {
        ready(self.ctx.resolve_community(&r.community).map(|membership| {
            let request = CommunityEnvelope::control(ControlPayload::RequestMEK {
                channel_id: r.channel,
                needed_generation: r.generation,
                requester_pseudonym: membership.pseudonym_key,
                cascade_index: 0,
            });
            crate::daemon::gossip::send(&self.ctx.gossip_tx, &membership.anchor, &request);
        }))
    }
}
