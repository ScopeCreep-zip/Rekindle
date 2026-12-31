//! `identity ssh` and `identity keyring`: what opens the unlocked identity
//! besides its passphrase.

use rekindle_client::keyring::Keyring;
use rekindle_client::ssh_agent::{enrolled_keys, AgentKey, EnrolledKey, SshAgent};
use rekindle_client::DaemonClient;
use rekindle_ipc::protocol::{factor, identity};
use rekindle_types::unlock::{FactorId, Factors};

use crate::cli::{KeyringCmd, SshCmd};
use crate::error::cmd;
use crate::helpers;
use crate::output::{format, OutputMode};

const REVOKED: &str = "no longer opens this identity or any copy of its files from before. Your \
                       passphrase and whatever else you enrolled work as they did.";

pub async fn ssh(cmd: &SshCmd, client: &DaemonClient, mode: OutputMode) -> anyhow::Result<()> {
    match cmd {
        SshCmd::Enroll {
            key,
            passphrase_file,
        } => {
            // Protected: the host asks for the identity's passphrase.
            helpers::set_passphrase_file(passphrase_file.clone());
            enroll_key(client, key.as_deref()).await
        }
        SshCmd::List => {
            let keys = ssh_keys(client).await?;
            let shown: Vec<_> = keys.iter().map(shown).collect();
            format::print_structured(&serde_json::Value::Array(shown), mode)
        }
        SshCmd::Revoke {
            key,
            passphrase_file,
        } => {
            helpers::set_passphrase_file(passphrase_file.clone());
            revoke_key(client, key).await
        }
    }
}

pub async fn keyring(
    cmd: &KeyringCmd,
    client: &DaemonClient,
    mode: OutputMode,
) -> anyhow::Result<()> {
    let factors = unlocked(client).await?;
    match cmd {
        KeyringCmd::Enroll { passphrase_file } => {
            helpers::set_passphrase_file(passphrase_file.clone());
            let request = Keyring::platform().enrol(&factors).await?;
            helpers::ask(client, request).await?;
            format::print_text(
                "This system's keyring opens this identity now. So does whoever can use the \
                 keyring while it is unlocked.",
            )
        }
        KeyringCmd::Status => {
            let enrolled = factors.enrolled.contains(&FactorId::Keyring);
            format::print_structured(&serde_json::json!({ "enrolled": enrolled }), mode)
        }
        KeyringCmd::Revoke { passphrase_file } => {
            helpers::set_passphrase_file(passphrase_file.clone());
            let factor = FactorId::Keyring;
            helpers::ask(client, factor::Revoke { factor }).await?;
            if let Err(why) = Keyring::platform().forget(&factors).await {
                format::eprint_line(&format!(
                    "{why}; the secret it still holds opens nothing any more"
                ));
            }
            format::print_text(&format!("The keyring {REVOKED}"))
        }
    }
}

/// The factors of the unlocked identity.
async fn unlocked(client: &DaemonClient) -> anyhow::Result<Factors> {
    let unlocked = client.ask(identity::Show).await?;
    let identity = unlocked
        .ok_or_else(|| anyhow::anyhow!(concat!("unlock the identity first: ", cmd!("unlock"))))?
        .public_key;
    Ok(client.ask(factor::Query { identity }).await?)
}

async fn ssh_keys(client: &DaemonClient) -> anyhow::Result<Vec<EnrolledKey>> {
    Ok(enrolled_keys(client.ask(factor::List).await?)?)
}

fn shown(key: &EnrolledKey) -> serde_json::Value {
    serde_json::json!({
        "fingerprint": key.fingerprint,
        "public_key": key.public_key,
    })
}

async fn enroll_key(client: &DaemonClient, wanted: Option<&str>) -> anyhow::Result<()> {
    let factors = unlocked(client).await?;
    let mut agent = SshAgent::connect().await?;
    let keys = agent.keys().await?;
    let key = choose(&keys, wanted)?;
    let request = agent.enrol(key, &factors).await?;
    helpers::ask(client, request).await?;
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

async fn revoke_key(client: &DaemonClient, wanted: &str) -> anyhow::Result<()> {
    let keys = ssh_keys(client).await?;
    let key = keys
        .iter()
        .find(|key| key.fingerprint == wanted)
        .ok_or_else(|| anyhow::anyhow!("no such key opens this identity"))?;
    let factor = FactorId::SshKey(key.id);
    helpers::ask(client, factor::Revoke { factor }).await?;
    format::print_text(&format!("That key {REVOKED}"))
}
