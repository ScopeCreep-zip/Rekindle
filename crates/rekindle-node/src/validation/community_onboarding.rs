//! A community's onboarding and welcome-screen requests (plan E3.1 D3): the
//! community key, the reader bounds of the onboarding flow and welcome
//! screen, and the onboarding answers' counts and ids.

use rekindle_governance::validate::bounds;
use rekindle_ipc::protocol::Refusal;
use rekindle_ipc::protocol::{community::settings, SettingsRequest};
use rekindle_types::governance::{
    GovernanceEntry, MAX_ONBOARDING_ID_CHARS, MAX_ONBOARDING_OPTIONS_PER_QUESTION,
    MAX_ONBOARDING_QUESTIONS,
};
use rekindle_types::presence::OnboardingAnswer;
use rekindle_utils::OsRandom;

use crate::host::adapters::governance::onboarding_map;

use super::{community, text, Checked};

/// An onboarding or welcome-screen request's fields.
pub(super) fn check(request: &SettingsRequest) -> Checked {
    match request {
        SettingsRequest::OnboardingConfigGet(settings::OnboardingConfigGet { community: key })
        | SettingsRequest::WelcomeScreenGet(settings::WelcomeScreenGet { community: key })
        | SettingsRequest::OnboardingComplete(settings::OnboardingComplete { community: key }) => {
            community(key)
        }
        SettingsRequest::OnboardingConfigSet(settings::OnboardingConfigSet {
            community: key,
            config,
        }) => community(key).and_then(|()| {
            // A new item's id is the Host's to mint; the check maps it with
            // one of the minted shape, which is always within bounds.
            let mut mint = || onboarding_map::mint_id(&OsRandom);
            within_bounds(onboarding_map::config_entry(config, &mut mint))
        }),
        SettingsRequest::WelcomeScreenSet(settings::WelcomeScreenSet {
            community: key,
            screen,
        }) => community(key).and_then(|()| within_bounds(onboarding_map::welcome_entry(screen))),
        SettingsRequest::OnboardingSubmit(settings::OnboardingSubmit {
            community: key,
            answers,
            ..
        }) => community(key).and_then(|()| onboarding_answers(answers)),
        other => unreachable!("{} is not an onboarding request", other.name()),
    }
}

/// An onboarding flow or welcome screen whose channel ids parse and whose
/// every field is within the bound readers apply (`bounds`).
fn within_bounds(entry: Result<GovernanceEntry, String>) -> Checked {
    let entry = entry.map_err(|e| Refusal::new(400, e))?;
    match bounds::out_of_bounds_field(&entry) {
        Some(field) => Err(Refusal::new(400, format!("{field} is out of bounds"))),
        None => Ok(()),
    }
}

/// Onboarding answers: at most one per question the flow may ask, each
/// naming at most as many options as a question offers.
fn onboarding_answers(answers: &[OnboardingAnswer]) -> Checked {
    if answers.len() > MAX_ONBOARDING_QUESTIONS {
        return Err(Refusal::new(
            400,
            "onboarding answers: more answers than questions",
        ));
    }
    for answer in answers {
        text(&answer.question_id, MAX_ONBOARDING_ID_CHARS, "question id")?;
        if answer.selected_options.len() > MAX_ONBOARDING_OPTIONS_PER_QUESTION {
            return Err(Refusal::new(
                400,
                "onboarding answer: more options than a question offers",
            ));
        }
        for option in &answer.selected_options {
            text(option, MAX_ONBOARDING_ID_CHARS, "option id")?;
        }
    }
    Ok(())
}
