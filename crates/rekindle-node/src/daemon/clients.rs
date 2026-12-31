//! Device-local client grants, installed only while their identity is unlocked.
//! The device vault owns durable authority; the registry is its live projection.

use rekindle_ipc::message::{AgentType, SecurityLevel};
use rekindle_ipc::protocol::{AgentCapability, IpcRequest};
use rekindle_vault::VaultKey;
use serde::{Deserialize, Serialize};

use super::dispatch::DaemonContext;

/// A refused grant mutation, classified independently of its safe display text.
pub(crate) struct GrantError {
    pub code: u32,
    pub message: String,
}

impl GrantError {
    fn new(code: u32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Debug for GrantError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GrantError")
            .field("code", &self.code)
            .field("message", &self.message)
            .finish()
    }
}

/// A human unlock proves administration; automation receives only named scopes.
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Grant {
    Human,
    Agent {
        name: String,
        agent_type: AgentType,
        capabilities: Vec<String>,
    },
}

impl Grant {
    fn registration(
        &self,
        key: &str,
    ) -> Result<(String, SecurityLevel, AgentType, Vec<AgentCapability>), String> {
        match self {
            Self::Human => Ok((
                format!("client-{key}"),
                SecurityLevel::Admin,
                AgentType::Human,
                Vec::new(),
            )),
            Self::Agent {
                name,
                agent_type,
                capabilities,
            } => {
                crate::validation::validate_request(&IpcRequest::AgentRegister {
                    public_key: key.to_owned(),
                    name: name.clone(),
                    agent_type: *agent_type,
                    capabilities: capabilities.clone(),
                })
                .map_err(|_| "invalid stored client grant".to_owned())?;
                let scopes = capabilities
                    .iter()
                    .map(|scope| {
                        AgentCapability::parse(scope)
                            .ok_or_else(|| "invalid stored client capability".to_owned())
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                Ok((name.clone(), SecurityLevel::Agent, *agent_type, scopes))
            }
        }
    }
}

fn address(key: &str) -> VaultKey {
    VaultKey::ClientKey {
        public_key: key.to_owned(),
    }
}

fn decode_key(key: &str) -> Result<[u8; 32], String> {
    let mut bytes = [0; 32];
    hex::decode_to_slice(key, &mut bytes).map_err(|_| "invalid stored client key".to_owned())?;
    Ok(bytes)
}

/// Register a successful human unlock without expanding an existing agent grant.
///
/// # Errors
/// The device vault is locked or the durable write fails.
pub async fn register_unlocking_client(ctx: &DaemonContext, key: &[u8; 32]) -> Result<(), String> {
    let mut registry = ctx.registry.write().await;
    if registry.lookup(key).is_some() {
        return Ok(());
    }
    let key_hex = hex::encode(key);
    let name = format!("client-{key_hex}");
    if registry.find_by_name(&name).is_some() {
        return Err("client registration name is already in use".into());
    }
    save(ctx, &key_hex, &Grant::Human)?;
    registry.register(
        name.clone(),
        *key,
        SecurityLevel::Admin,
        AgentType::Human,
        Vec::new(),
    );
    ctx.unlocked_clients.lock().push(name);
    Ok(())
}

fn save(ctx: &DaemonContext, key: &str, grant: &Grant) -> Result<(), String> {
    let bytes = serde_json::to_vec(grant).map_err(|_| "client grant cannot be encoded")?;
    let guard = ctx.device_vault.lock();
    let vault = guard.as_ref().ok_or("no identity is unlocked")?;
    if vault
        .get(&address(key))
        .map_err(|_| "client grant could not be read")?
        .is_some()
    {
        return Err("client key already has a durable grant".into());
    }
    vault
        .put(&address(key), &bytes)
        .map_err(|_| "client grant could not be saved".to_owned())
}

/// Save reviewed authority for a distinct key before making it usable on the bus.
pub(crate) async fn register_agent(
    ctx: &DaemonContext,
    key: &str,
    name: &str,
    agent_type: AgentType,
    capabilities: &[String],
) -> Result<(), GrantError> {
    let key_bytes = decode_key(key).map_err(|message| GrantError::new(400, message))?;
    let key = hex::encode(key_bytes);
    let grant = Grant::Agent {
        name: name.to_owned(),
        agent_type,
        capabilities: capabilities.to_vec(),
    };
    let (name, level, kind, scopes) = grant
        .registration(&key)
        .map_err(|message| GrantError::new(400, message))?;
    let mut registry = ctx.registry.write().await;
    if registry.find_by_name(&name).is_some() || registry.lookup(&key_bytes).is_some() {
        return Err(GrantError::new(
            409,
            "agent name or key is already registered",
        ));
    }
    save(ctx, &key, &grant).map_err(|message| GrantError::new(500, message))?;
    registry.register(name.clone(), key_bytes, level, kind, scopes);
    ctx.unlocked_clients.lock().push(name);
    Ok(())
}

/// Restore grants from this device only. A malformed grant fails the unlock.
///
/// # Errors
/// A grant cannot be read, validated or installed without a collision.
pub async fn load(ctx: &DaemonContext) -> Result<(), String> {
    let grants = {
        let guard = ctx.device_vault.lock();
        let vault = guard.as_ref().ok_or("device vault is locked")?;
        let keys = vault
            .list("clients")
            .map_err(|_| "client grants cannot be listed")?;
        let mut grants = Vec::with_capacity(keys.len());
        for at in keys {
            if let VaultKey::ClientKey { ref public_key } = at {
                let bytes = vault
                    .get(&at)
                    .map_err(|_| "client grant cannot be read")?
                    .ok_or("client grant is missing")?;
                let grant: Grant =
                    serde_json::from_slice(&bytes).map_err(|_| "invalid stored client grant")?;
                grants.push((decode_key(public_key)?, grant.registration(public_key)?));
            }
        }
        grants
    };
    let mut registry = ctx.registry.write().await;
    let mut names = std::collections::HashSet::new();
    let mut keys = std::collections::HashSet::new();
    for (key, (name, ..)) in &grants {
        if !names.insert(name)
            || !keys.insert(key)
            || registry.find_by_name(name).is_some()
            || registry.lookup(key).is_some()
        {
            return Err("stored client grants conflict".into());
        }
    }
    for (key, (name, level, kind, scopes)) in grants {
        registry.register(name.clone(), key, level, kind, scopes);
        ctx.unlocked_clients.lock().push(name);
    }
    Ok(())
}

/// Delete durable authority before revoking every live connection using it.
pub(crate) async fn revoke(ctx: &DaemonContext, name: &str) -> Result<u64, GrantError> {
    let mut registry = ctx.registry.write().await;
    let identity = registry
        .find_by_name(name)
        .ok_or_else(|| GrantError::new(404, "agent is not registered"))?;
    if !ctx.unlocked_clients.lock().iter().any(|held| held == name) {
        return Err(GrantError::new(
            409,
            "this registration is not an identity client grant",
        ));
    }
    let revoked = identity.current_pubkey;
    let key = hex::encode(revoked);
    let generation = identity.generation;
    {
        let guard = ctx.device_vault.lock();
        let vault = guard
            .as_ref()
            .ok_or_else(|| GrantError::new(423, "no identity is unlocked"))?;
        vault
            .delete(&address(&key))
            .map_err(|_| GrantError::new(500, "client grant could not be revoked"))?;
    }
    registry.revoke_by_name(name);
    ctx.unlocked_clients.lock().retain(|held| held != name);
    crate::host::gate::clear_agent(ctx, revoked);
    Ok(generation)
}

/// Drop all live identity grants when locking, retaining their device-local storage.
pub async fn unload(ctx: &DaemonContext) {
    let mut registry = ctx.registry.write().await;
    for name in std::mem::take(&mut *ctx.unlocked_clients.lock()) {
        registry.revoke_by_name(&name);
    }
}
