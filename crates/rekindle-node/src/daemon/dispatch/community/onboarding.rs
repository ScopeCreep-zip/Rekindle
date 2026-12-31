//! A community's onboarding and welcome screen (plan E3.1 D3).

use std::future::{ready, Future};

use rekindle_ipc::protocol::community::settings::{
    OnboardingComplete, OnboardingConfigGet, OnboardingConfigSet, OnboardingSubmit,
    WelcomeScreenGet, WelcomeScreenSet,
};
use rekindle_ipc::protocol::{Answer, Handle, Refusal};

use super::Communities;
use crate::host::adapters::governance::onboarding::OnboardingRefusal;

impl From<OnboardingRefusal> for Refusal {
    fn from(refusal: OnboardingRefusal) -> Self {
        Self::new(refusal.code().into(), refusal.to_string())
    }
}

impl Handle<OnboardingConfigGet> for Communities<'_> {
    fn handle(
        &self,
        r: OnboardingConfigGet,
    ) -> impl Future<Output = Answer<OnboardingConfigGet>> + Send {
        ready(
            self.anchor(&r.community)
                .map(|community| self.governance().onboarding_config(&community)),
        )
    }
}

impl Handle<OnboardingConfigSet> for Communities<'_> {
    async fn handle(&self, r: OnboardingConfigSet) -> Answer<OnboardingConfigSet> {
        let community = self.attached(&r.community)?;
        Ok(self
            .governance()
            .set_onboarding_config(&community, &r.config)
            .await?)
    }
}

impl Handle<WelcomeScreenGet> for Communities<'_> {
    fn handle(&self, r: WelcomeScreenGet) -> impl Future<Output = Answer<WelcomeScreenGet>> + Send {
        ready(
            self.anchor(&r.community)
                .map(|community| self.governance().welcome_screen(&community)),
        )
    }
}

impl Handle<WelcomeScreenSet> for Communities<'_> {
    async fn handle(&self, r: WelcomeScreenSet) -> Answer<WelcomeScreenSet> {
        let community = self.attached(&r.community)?;
        Ok(self
            .governance()
            .set_welcome_screen(&community, &r.screen)
            .await?)
    }
}

impl Handle<OnboardingSubmit> for Communities<'_> {
    async fn handle(&self, r: OnboardingSubmit) -> Answer<OnboardingSubmit> {
        let community = self.attached(&r.community)?;
        Ok(self
            .governance()
            .submit_onboarding_answers(&community, r.answers, r.acknowledged_rules)
            .await?)
    }
}

impl Handle<OnboardingComplete> for Communities<'_> {
    async fn handle(&self, r: OnboardingComplete) -> Answer<OnboardingComplete> {
        let community = self.anchor(&r.community)?;
        Ok(self
            .governance()
            .mark_onboarding_complete(&community)
            .await?)
    }
}
