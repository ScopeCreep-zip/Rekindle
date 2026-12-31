//! The onboarding and welcome-screen commands (plan E3.1 D3): host calls,
//! answered by the Host's governance adapter
//! (`rekindle-node`'s `host/adapters/governance/onboarding.rs`).

use rekindle_ipc::protocol::community::settings;
use rekindle_types::dto::onboarding::{
    OnboardingConfigDto, OnboardingConfigEdit, WelcomeScreenDto,
};
use rekindle_types::dto::{CommandError, Done};
use rekindle_types::presence::OnboardingAnswer;
use tauri::State;

use crate::host_call;
use crate::state::SharedState;

#[tauri::command]
pub async fn get_onboarding_config(
    state: State<'_, SharedState>,
    community_id: String,
) -> Result<Done<OnboardingConfigDto>, CommandError> {
    let request = settings::OnboardingConfigGet {
        community: community_id,
    };
    host_call::ask(&state, request).await
}

#[tauri::command]
pub async fn set_onboarding_config(
    state: State<'_, SharedState>,
    community_id: String,
    config: OnboardingConfigEdit,
) -> Result<Done<()>, CommandError> {
    let request = settings::OnboardingConfigSet {
        community: community_id,
        config,
    };
    host_call::ask(&state, request).await
}

#[tauri::command]
pub async fn get_welcome_screen(
    state: State<'_, SharedState>,
    community_id: String,
) -> Result<Done<WelcomeScreenDto>, CommandError> {
    let request = settings::WelcomeScreenGet {
        community: community_id,
    };
    host_call::ask(&state, request).await
}

#[tauri::command]
pub async fn set_welcome_screen(
    state: State<'_, SharedState>,
    community_id: String,
    screen: WelcomeScreenDto,
) -> Result<Done<()>, CommandError> {
    let request = settings::WelcomeScreenSet {
        community: community_id,
        screen,
    };
    host_call::ask(&state, request).await
}

#[tauri::command]
pub async fn submit_onboarding_answers(
    state: State<'_, SharedState>,
    community_id: String,
    answers: Vec<OnboardingAnswer>,
    acknowledged_rules: bool,
) -> Result<Done<()>, CommandError> {
    let request = settings::OnboardingSubmit {
        community: community_id,
        answers,
        acknowledged_rules,
    };
    host_call::ask(&state, request).await
}

#[tauri::command]
pub async fn mark_onboarding_complete(
    state: State<'_, SharedState>,
    community_id: String,
) -> Result<Done<()>, CommandError> {
    let request = settings::OnboardingComplete {
        community: community_id,
    };
    host_call::ask(&state, request).await
}
