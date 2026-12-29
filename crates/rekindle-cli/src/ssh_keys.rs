//! `identity ssh`: the SSH keys that open the unlocked identity.

use rekindle_client::ssh_agent::{fingerprint_of, AgentKey, SshAgent};
use rekindle_client::DaemonClient;
use rekindle_ipc::protocol::{factor, identity};
use rekindle_types::unlock::EnrolledSshKey;

use crate::cli::SshCmd;
use crate::error::cmd;
use crate::helpers;
use crate::output::{format, OutputMode};

pub async fn dispatch(cmd: &SshCmd, client: &DaemonClient, mode: OutputMode) -> anyhow::Result<()> {
    match cmd {
        SshCmd::Enroll {
            key,
            passphrase_file,
        } => {
            // Protected: the host asks for the identity's passphrase.
            helpers::set_passphrase_file(passphrase_file.clone());
            enroll(client, key.as_deref()).await
        }
        SshCmd::List => {
            let keys = enrolled(client).await?;
            let shown: Vec<_> = keys.iter().map(shown).collect();
            format::print_structured(&serde_json::Value::Array(shown), mode)
        }
        SshCmd::Revoke {
            key,
            passphrase_file,
        } => {
            helpers::set_passphrase_file(passphrase_file.clone());
            revoke(client, key).await
        }
    }
}

async fn enrolled(client: &DaemonClient) -> anyhow::Result<Vec<EnrolledSshKey>> {
    Ok(client.ask(factor::SshKeyList).await?)
}

fn shown(key: &EnrolledSshKey) -> serde_json::Value {
    serde_json::json!({
        "fingerprint": fingerprint_of(key),
        "public_key": key.public_key,
    })
}

async fn enroll(client: &DaemonClient, wanted: Option<&str>) -> anyhow::Result<()> {
    let unlocked = client.ask(identity::Show).await?;
    let identity = unlocked
        .ok_or_else(|| anyhow::anyhow!(concat!("unlock the identity first: ", cmd!("unlock"))))?
        .public_key;
    let factors = client.ask(factor::Query { identity }).await?;
    let mut agent = SshAgent::connect().await?;
    let keys = agent.keys().await?;
    let key = choose(&keys, wanted)?;
    let request = agent.enrol(key, &factors).await?;
    helpers::send(client, request.into()).await?;
    format::print_text(&format!(
        "{} opens this identity now. So does whoever can use an agent that holds it.",
        key.fingerprint()
    ))
}

/// The key named, or the only one there is.
fn choose<'a>(keys: &'a [AgentKey], wanted: Option<&str>) -> anyhow::Result<&'a AgentKey> {
    match (wanted, keys) {
        (Some(wanted), keys) => keys
            .iter()
            .find(|key| key.fingerprint() == wanted)
            .ok_or_else(|| anyhow::anyhow!("your SSH agent does not hold that key")),
        (None, []) => anyhow::bail!("your SSH agent holds no key; add one with ssh-add"),
        (None, [only]) => Ok(only),
        (None, several) => {
            let list: Vec<String> = several
                .iter()
                .map(|key| format!("  {} {}", key.fingerprint(), key.comment()))
                .collect();
            anyhow::bail!(
                "your SSH agent holds several keys; name one with --key:\n{}",
                list.join("\n")
            )
        }
    }
}

async fn revoke(client: &DaemonClient, wanted: &str) -> anyhow::Result<()> {
    let keys = enrolled(client).await?;
    let key = keys
        .iter()
        .find(|key| fingerprint_of(key).as_deref() == Some(wanted))
        .ok_or_else(|| anyhow::anyhow!("no such key opens this identity"))?;
    helpers::send(client, factor::SshKeyRevoke { id: key.id }.into()).await?;
    format::print_text(
        "That key no longer opens this identity, and neither does any copy of its files from \
         before. Your other keys and your passphrase work as they did.",
    )
}
