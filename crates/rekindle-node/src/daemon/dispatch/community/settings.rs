//! Our per-community profile and presence consent, the community's pictures
//! and its policy (plan E3.1 D4).

use std::future::{ready, Future};

use rekindle_ipc::protocol::community::settings::{
    CommunityAvatarGet, CommunityGetPresencePolicy, CommunityPolicyGet, CommunityPolicySet,
    CommunitySetAvatar, CommunitySetBanner, CommunitySetDisplayName, CommunitySetPresencePolicy,
    CommunitySetPresencePolicyField, CommunityUpdateProfile,
};
use rekindle_ipc::protocol::{Answer, Handle, Refusal};
use rekindle_types::image_kind::ImageKind;
use rekindle_types::presence::PresenceSharingPolicy;

use super::Communities;
use crate::daemon::dispatch::runtime_refused;
use crate::host::adapters::governance::community_pictures::PictureSlot;
use crate::host::adapters::governance::community_profile::PolicyEdit;

impl Handle<CommunityUpdateProfile> for Communities<'_> {
    async fn handle(&self, r: CommunityUpdateProfile) -> Answer<CommunityUpdateProfile> {
        let community = self.anchor(&r.community)?;
        self.governance()
            .update_profile(&community, r.patch)
            .await
            .map_err(|e| Refusal::new(404, format!("community profile: {e}")))
    }
}

impl Handle<CommunitySetDisplayName> for Communities<'_> {
    async fn handle(&self, r: CommunitySetDisplayName) -> Answer<CommunitySetDisplayName> {
        let community = self.anchor(&r.community)?;
        self.governance()
            .set_display_name(&community, r.display_name)
            .await
            .map_err(|e| Refusal::new(400, format!("community name: {e}")))
    }
}

impl Communities<'_> {
    /// Change what we share of our presence in the community `named`.
    async fn share_presence(
        &self,
        named: &str,
        update: impl FnOnce(&mut PresenceSharingPolicy) + Send + 'static,
    ) -> Result<(), Refusal> {
        let community = self.anchor(named)?;
        self.governance()
            .edit_presence_policy(&community, update)
            .await
            .map_err(|e| Refusal::new(500, format!("presence policy: {e}")))
    }

    /// Cache an uploaded picture; its hash.
    async fn set_picture(
        &self,
        named: &str,
        image: Vec<u8>,
        kind: ImageKind,
        slot: PictureSlot,
    ) -> Result<String, Refusal> {
        let community = self.anchor(named)?;
        self.governance()
            .set_community_picture(&community, image, kind, slot)
            .await
            .map_err(|e| Refusal::new(400, format!("community picture: {e}")))
    }
}

impl Handle<CommunitySetPresencePolicy> for Communities<'_> {
    async fn handle(&self, r: CommunitySetPresencePolicy) -> Answer<CommunitySetPresencePolicy> {
        self.share_presence(&r.community, move |policy| *policy = r.policy)
            .await
    }
}

impl Handle<CommunitySetPresencePolicyField> for Communities<'_> {
    async fn handle(
        &self,
        r: CommunitySetPresencePolicyField,
    ) -> Answer<CommunitySetPresencePolicyField> {
        self.share_presence(&r.community, move |policy| r.field.apply(policy))
            .await
    }
}

impl Handle<CommunityGetPresencePolicy> for Communities<'_> {
    fn handle(
        &self,
        r: CommunityGetPresencePolicy,
    ) -> impl Future<Output = Answer<CommunityGetPresencePolicy>> + Send {
        ready(self.anchor(&r.community).and_then(|community| {
            crate::host::adapters::presence::stored_policy(self.ctx, &community)
                .ok_or_else(|| Refusal::new(404, "community presence policy not found"))
        }))
    }
}

impl Handle<CommunitySetAvatar> for Communities<'_> {
    async fn handle(&self, r: CommunitySetAvatar) -> Answer<CommunitySetAvatar> {
        self.set_picture(&r.community, r.image, r.kind, PictureSlot::Avatar)
            .await
    }
}

impl Handle<CommunitySetBanner> for Communities<'_> {
    async fn handle(&self, r: CommunitySetBanner) -> Answer<CommunitySetBanner> {
        self.set_picture(&r.community, r.image, r.kind, PictureSlot::Banner)
            .await
    }
}

impl Handle<CommunityAvatarGet> for Communities<'_> {
    async fn handle(&self, r: CommunityAvatarGet) -> Answer<CommunityAvatarGet> {
        let community = self.anchor(&r.community)?;
        self.governance()
            .community_picture_data_url(&community, &r.hash)
            .await
            .map_err(|e| Refusal::new(500, format!("community picture: {e}")))
    }
}

impl Handle<CommunityPolicyGet> for Communities<'_> {
    fn handle(
        &self,
        r: CommunityPolicyGet,
    ) -> impl Future<Output = Answer<CommunityPolicyGet>> + Send {
        ready(self.anchor(&r.community).and_then(|community| {
            self.governance()
                .community_policy(&community)
                .map_err(|e| runtime_refused(&e, "community policy"))
        }))
    }
}

impl Handle<CommunityPolicySet> for Communities<'_> {
    async fn handle(&self, r: CommunityPolicySet) -> Answer<CommunityPolicySet> {
        let community = self.anchor(&r.community)?;
        let edit = PolicyEdit {
            policy_text: r.policy_text,
            max_joins_per_interval: r.max_joins_per_interval,
            join_interval_seconds: r.join_interval_seconds,
        };
        self.governance()
            .set_community_policy(&community, edit)
            .await
            .map_err(|e| runtime_refused(&e, "community policy"))
    }
}
