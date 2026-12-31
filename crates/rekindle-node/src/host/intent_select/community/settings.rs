//! The selection of a community settings request (plans D3.3, E3.1).

use rekindle_ipc::protocol::community::settings;

use super::{
    community, members, DaemonContext, Refusal, Reversibility, Selection, SettingsRequest, Subject,
};

/// Fill `s` for a community settings request: its profile, pictures,
/// policy, onboarding flow, welcome screen and our onboarding.
///
/// # Errors
/// The community is not joined.
pub(super) fn selection(
    ctx: &DaemonContext,
    request: &SettingsRequest,
    s: &mut Selection,
) -> Result<(), Refusal> {
    match request {
        SettingsRequest::CommunityUpdateProfile(settings::CommunityUpdateProfile {
            community: target,
            ..
        })
        | SettingsRequest::CommunitySetDisplayName(settings::CommunitySetDisplayName {
            community: target,
            ..
        })
        | SettingsRequest::CommunitySetAvatar(settings::CommunitySetAvatar {
            community: target,
            ..
        })
        | SettingsRequest::CommunitySetBanner(settings::CommunitySetBanner {
            community: target,
            ..
        }) => {
            let (id, name) = community(ctx, target)?;
            s.reversibility = Reversibility::Undoable;
            s.subject = Subject::Community { id, name };
        }
        SettingsRequest::CommunityPolicySet(settings::CommunityPolicySet {
            community: target,
            ..
        }) => {
            let (id, name) = community(ctx, target)?;
            s.reversibility = Reversibility::Undoable;
            s.notifies = members(ctx, &id);
            s.subject = Subject::Community { id, name };
        }
        SettingsRequest::OnboardingConfigSet(settings::OnboardingConfigSet {
            community: target,
            ..
        })
        | SettingsRequest::WelcomeScreenSet(settings::WelcomeScreenSet {
            community: target, ..
        }) => {
            let (id, name) = community(ctx, target)?;
            s.notifies = members(ctx, &id);
            s.subject = Subject::Community { id, name };
        }
        SettingsRequest::OnboardingSubmit(settings::OnboardingSubmit {
            community: target, ..
        })
        | SettingsRequest::CommunitySetPresencePolicyField(
            settings::CommunitySetPresencePolicyField {
                community: target, ..
            },
        )
        | SettingsRequest::CommunitySetPresencePolicy(settings::CommunitySetPresencePolicy {
            community: target,
            ..
        })
        | SettingsRequest::OnboardingComplete(settings::OnboardingComplete { community: target }) =>
        {
            let (id, name) = community(ctx, target)?;
            s.subject = Subject::Community { id, name };
        }
        SettingsRequest::OnboardingConfigGet(_)
        | SettingsRequest::WelcomeScreenGet(_)
        | SettingsRequest::CommunityAvatarGet(_)
        | SettingsRequest::CommunityGetPresencePolicy(_)
        | SettingsRequest::CommunityPolicyGet(_) => {}
    }
    Ok(())
}
