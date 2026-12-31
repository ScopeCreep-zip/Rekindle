//! JSON API adapter. It never starts a daemon, prompts or commits a held
//! review: what the Host holds goes to the caller as data. Its methods are
//! the Host's requests themselves (`rekindle_ipc::api`).

use rekindle_client::{ClientError, DaemonClient};
use rekindle_ipc::api::{self, API_VERSION};
use rekindle_types::subscription_events::SubscriptionFilter;
use serde_json::{json, Value};

use crate::cli::{ApiArgs, ApiCmd};
use crate::output::{format, OutputMode};
use crate::{api_session, helpers, watch};

/// Run the command and print what it answers; the exit code.
pub async fn run(args: &ApiArgs, agent: Option<&str>) -> i32 {
    // A stream is a line for each thing it says, its error among them.
    let mode = match args.command {
        ApiCmd::Events | ApiCmd::Session { .. } => OutputMode::Jsonl,
        ApiCmd::List | ApiCmd::Describe { .. } | ApiCmd::Call { .. } => OutputMode::Json,
    };
    let (value, code) = match dispatch(args, agent).await {
        Ok(Some(value)) => (json!({ "version": API_VERSION, "result": value }), 0),
        Ok(None) => return 0,
        Err(error) => (
            json!({ "version": API_VERSION, "error": failure(&error) }),
            crate::error::exit_code(&error),
        ),
    };
    if format::print_structured(&value, mode).is_err() {
        return 1;
    }
    code
}

/// What the command answers; `None` when it printed as it went.
async fn dispatch(args: &ApiArgs, agent: Option<&str>) -> anyhow::Result<Option<Value>> {
    anyhow::ensure!(
        args.version == API_VERSION,
        "this is version {API_VERSION} of the interface, and no other"
    );
    match &args.command {
        ApiCmd::List => Ok(Some(serde_json::to_value(api::actions())?)),
        ApiCmd::Describe { method } => Ok(Some(serde_json::to_value(api::action(method)?)?)),
        ApiCmd::Call { method, input } => {
            let input = input.as_deref().map(helpers::read_text).transpose()?;
            let request = api::request(method, input.as_ref().map(|text| text.as_str()))?;
            let client = connect(agent).await?;
            let result = outcome(&client, request).await;
            client.shutdown().await;
            result.map(Some)
        }
        ApiCmd::Events => {
            let every = vec![SubscriptionFilter::all()];
            let shown = |_: &_| Some(String::new());
            watch::stream(&connect(agent).await?, every, OutputMode::Jsonl, shown).await?;
            Ok(None)
        }
        ApiCmd::Session { events } => {
            api_session::run(&connect(agent).await?, *events).await?;
            Ok(None)
        }
    }
}

async fn connect(agent: Option<&str>) -> Result<DaemonClient, ClientError> {
    match agent {
        Some(name) => DaemonClient::connect_agent(name).await,
        None => DaemonClient::connect().await,
    }
}

/// The Host's answer to `request`: that it ran, or the review it holds.
pub async fn outcome(
    client: &DaemonClient,
    request: rekindle_ipc::protocol::IpcRequest,
) -> anyhow::Result<Value> {
    match client.request_outcome(request).await {
        Ok(ran) => Ok(json!({
            "status": "ok",
            "data": ran.data,
            "reversibility": ran.reversibility,
            "undo": ran.undo,
        })),
        Err(ClientError::IntentRequired(review)) => {
            Ok(json!({ "status": "review_required", "review": review }))
        }
        Err(error) => Err(error.into()),
    }
}

/// `error` as every command reports one.
pub fn failure(error: &anyhow::Error) -> Value {
    crate::error::to_json(error)["error"].take()
}
