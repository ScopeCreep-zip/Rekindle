//! Automation uses a separate credential; only the Host authorizes its scopes.

use rekindle_client::DaemonClient;
use rekindle_ipc::protocol::{host, IpcRequest};

use crate::cli::AgentCmd;
use crate::output::{self, OutputMode};

pub async fn key(name: &str, mode: OutputMode) -> anyhow::Result<()> {
    let stem = rekindle_client::client::agent_key_name(name)?;
    let key = rekindle_ipc::noise_keys::load_or_create_agent_keypair(&stem).await?;
    let public_key = hex::encode(key.public());
    output::format::print_structured(
        &serde_json::json!({"name": name, "public_key": public_key}),
        mode,
    )
}

pub async fn dispatch(
    cmd: &AgentCmd,
    client: &DaemonClient,
    mode: OutputMode,
) -> anyhow::Result<()> {
    let request = match cmd {
        AgentCmd::Key { .. } => unreachable!("key creation is handled before connecting"),
        AgentCmd::Register {
            name,
            public_key,
            capability,
        } => IpcRequest::from(host::AgentRegister {
            public_key: public_key.clone(),
            name: name.clone(),
            agent_type: rekindle_ipc::message::AgentType::Bot,
            capabilities: capability.clone(),
        }),
        AgentCmd::Revoke { name } => IpcRequest::from(host::AgentRevoke { name: name.clone() }),
    };
    crate::helpers::send_and_print(client, request, mode).await
}
