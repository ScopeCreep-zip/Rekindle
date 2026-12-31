//! The community settings: our per-community profile and pictures, the policy, onboarding and the welcome screen (plan E3.1), carried as `CommunityRequest::Settings`.

use rekindle_types::dto::community::CommunityPolicyView;
use rekindle_types::dto::community_profile::{CommunityProfilePatch, ProfileField};
use rekindle_types::dto::onboarding::{OnboardingConfigEdit, WelcomeScreenDto};
use rekindle_types::presence::{OnboardingAnswer, PresencePolicyField};

use crate::protocol::request::{domain, redacted, request};
use crate::protocol::AgentCapability;

request! {
    /// Edit our own community profile. Each field can stay, clear, or be set.
    CommunityUpdateProfile {
        community: String,
        #[serde(with = "rekindle_types::wire_json")]
        patch: CommunityProfilePatch,
    },
    "CommunityUpdateProfile", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

impl std::fmt::Debug for CommunityUpdateProfile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self { community, patch } = self;
        f.debug_struct("CommunityUpdateProfile")
            .field("community", community)
            .field("bio_len", &patch.bio.value().map(String::len))
            .field("pronouns_len", &patch.pronouns.value().map(String::len))
            .field("theme_color", &patch.theme_color)
            .field("badges", &patch.badges.value().map(Vec::len))
            .field("avatar_ref", &patch.avatar_ref)
            .field("banner_ref", &patch.banner_ref)
            .field(
                "custom_status_len",
                &patch.custom_status.value().map(String::len),
            )
            .field(
                "display_name_len",
                &patch.display_name.value().map(String::len),
            )
            .finish()
    }
}

request! {
    /// Our name on the community card. Clearing restores the short pseudonym
    /// fingerprint.
    CommunitySetDisplayName {
        community: String,
        #[serde(with = "rekindle_types::wire_json")]
        display_name: ProfileField<String>,
    },
    "CommunitySetDisplayName", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// Our presence sharing consent in one community (local only, never
    /// published; architecture §10 / §16.3): what our beat and card share.
    #[derive(Debug)]
    CommunitySetPresencePolicy {
        community: String,
        policy: rekindle_types::presence::PresenceSharingPolicy,
    },
    "CommunitySetPresencePolicy", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// Cache `image`, declared to be `kind`, as a community avatar (a WebP
    /// of at most 128 px a side); answered with its BLAKE3 hex hash.
    CommunitySetAvatar {
        community: String,
        image: Vec<u8>,
        kind: rekindle_types::image_kind::ImageKind,
    },
    "CommunitySetAvatar", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => String
}

request! {
    /// The same for a banner (at most 600 × 200 px).
    CommunitySetBanner {
        community: String,
        image: Vec<u8>,
        kind: rekindle_types::image_kind::ImageKind,
    },
    "CommunitySetBanner", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => String
}

request! {
    /// A cached avatar or banner by its hash, as a `data:image/webp` URL;
    /// `None` when it is not cached.
    #[derive(Debug)]
    CommunityAvatarGet { community: String, hash: String },
    "CommunityAvatarGet", Query, Authenticated, Some(AgentCapability::CommunitiesRead)
        => Option<String>
}

request! {
    /// The community's policy text and raid thresholds.
    #[derive(Debug)]
    CommunityPolicyGet { community: String },
    "CommunityPolicyGet", Query, Authenticated, Some(AgentCapability::CommunitiesRead)
        => CommunityPolicyView
}

request! {
    /// Write a new community policy (`MANAGE_COMMUNITY`).
    CommunityPolicySet {
        community: String,
        policy_text: Option<String>,
        max_joins_per_interval: u32,
        join_interval_seconds: u32,
    },
    "CommunityPolicySet", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// A community's onboarding flow (the empty default when none is set).
    #[derive(Debug)]
    OnboardingConfigGet { community: String },
    "OnboardingConfigGet", Query, Authenticated, Some(AgentCapability::CommunitiesRead)
        => rekindle_types::dto::onboarding::OnboardingConfigDto
}

request! {
    /// Set a community's onboarding flow (`MANAGE_COMMUNITY`).
    OnboardingConfigSet {
        community: String,
        #[serde(with = "rekindle_types::wire_json")]
        config: OnboardingConfigEdit,
    },
    "OnboardingConfigSet", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

impl std::fmt::Debug for OnboardingConfigSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self { community, config } = self;
        f.debug_struct("OnboardingConfigSet")
            .field("community", community)
            .field("questions", &config.questions.len())
            .finish_non_exhaustive()
    }
}

request! {
    /// A community's welcome screen (the empty default when none is set).
    #[derive(Debug)]
    WelcomeScreenGet { community: String },
    "WelcomeScreenGet", Query, Authenticated, Some(AgentCapability::CommunitiesRead)
        => rekindle_types::dto::onboarding::WelcomeScreenDto
}

request! {
    /// Set a community's welcome screen (`MANAGE_COMMUNITY`).
    WelcomeScreenSet {
        community: String,
        #[serde(with = "rekindle_types::wire_json")]
        screen: WelcomeScreenDto,
    },
    "WelcomeScreenSet", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

impl std::fmt::Debug for WelcomeScreenSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self { community, screen } = self;
        f.debug_struct("WelcomeScreenSet")
            .field("community", community)
            .field("channels", &screen.channels.len())
            .finish_non_exhaustive()
    }
}

request! {
    /// Answer a community's onboarding questions; a gated community needs
    /// `acknowledged_rules`.
    OnboardingSubmit {
        community: String,
        answers: Vec<OnboardingAnswer>,
        acknowledged_rules: bool,
    },
    "OnboardingSubmit", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// Our onboarding of a community is done.
    #[derive(Debug)]
    OnboardingComplete { community: String },
    "OnboardingComplete", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// Read our presence sharing consent in a joined community.
    #[derive(Debug)]
    CommunityGetPresencePolicy { community: String },
    "CommunityGetPresencePolicy", Query, Authenticated, Some(AgentCapability::CommunitiesRead)
        => rekindle_types::presence::PresenceSharingPolicy
}

request! {
    /// Change one presence consent field, keeping the other fields as stored.
    CommunitySetPresencePolicyField {
        community: String,
        field: PresencePolicyField,
    },
    "CommunitySetPresencePolicyField", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

// A name, a policy and an answer are a member's own words, a picture is long,
// and what someone shares of their presence is their own.
redacted!(
    CommunitySetDisplayName { community; display_name },
    CommunitySetAvatar { community, kind; image },
    CommunitySetBanner { community, kind; image },
    CommunityPolicySet { community, max_joins_per_interval, join_interval_seconds; policy_text },
    OnboardingSubmit { community, acknowledged_rules; answers },
    CommunitySetPresencePolicyField { community; },
);

domain! {
    /// A community settings request.
    SettingsRequest in Community::Settings {
        CommunityUpdateProfile,
        CommunitySetDisplayName,
        CommunitySetPresencePolicy,
        CommunitySetAvatar,
        CommunitySetBanner,
        CommunityAvatarGet,
        CommunityPolicyGet,
        CommunityPolicySet,
        OnboardingConfigGet,
        OnboardingConfigSet,
        WelcomeScreenGet,
        WelcomeScreenSet,
        OnboardingSubmit,
        OnboardingComplete,
        CommunityGetPresencePolicy,
        CommunitySetPresencePolicyField,
    }
}

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
