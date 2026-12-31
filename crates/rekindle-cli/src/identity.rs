//! Identity commands: init, unlock, lock, logout, and `identity`'s list,
//! show, export, import, rotate and delete.

use std::path::Path;

use anyhow::Context as _;
use base64::Engine as _;
use rekindle_ipc::protocol::{identity, node, Request};

use crate::cli::{ExportCmd, IdentityCmd, ImportCmd, InitArgs, UnlockArgs};
use crate::error::cmd;
use crate::helpers::{self, ask_and_print as shown};
use crate::output::format;
use crate::output::OutputMode;
use rekindle_client::{unlock, DaemonClient};
use rekindle_types::unlock::UnlockProof;

/// Ask `request`, which answers nothing, and say `words` when it is done.
async fn done<R>(
    client: &DaemonClient,
    request: R,
    mode: OutputMode,
    words: &str,
) -> anyhow::Result<()>
where
    R: Request<Answer = ()>,
{
    helpers::ask(client, request).await?;
    if mode.is_structured() {
        format::print_structured(&serde_json::Value::Null, mode)
    } else {
        format::print_text(words)
    }
}

pub async fn cmd_init(
    args: &InitArgs,
    client: &DaemonClient,
    mode: OutputMode,
) -> anyhow::Result<()> {
    if args.wipe_all_data {
        // Protected: the Host asks for a passphrase.
        helpers::set_passphrase_file(args.passphrase_file.clone());
        return done(client, node::Wipe, mode, "Everything was deleted.").await;
    }

    // Before anything is made: an identity whose backup then fails is one
    // its owner may believe is backed up.
    if let Some(path) = &args.export_identity {
        anyhow::ensure!(
            !path.try_exists()?,
            "{} is already there; name a new file for the backup",
            path.display()
        );
    }
    let display_name = helpers::resolve_display_name(args.display_name.as_deref())?;
    let passphrase = helpers::read_passphrase(
        "Passphrase for this identity",
        args.passphrase_file.as_deref(),
    )?;

    // One request creates the identity and unlocks it.
    format::step_header(1, 1, "Creating and unlocking the identity")?;
    let created = helpers::ask(
        client,
        identity::Create {
            display_name: Some(display_name),
            passphrase: passphrase.as_str().into(),
        },
    )
    .await?;
    format::step_done("daemon operational")?;
    if let Some(path) = &args.export_identity {
        export_with(client, path, &passphrase)
            .await
            .context("the identity was created, but its backup was not written")?;
    }

    if mode.is_structured() {
        format::print_structured(&serde_json::to_value(&created)?, mode)
    } else {
        format::print_text("\nIdentity created successfully.")?;
        format::print_text(&format!("  Public key: {}", created.public_key))?;
        format::print_text(&format!("  Display name: {}", created.display_name))?;
        format::print_text("\nNext steps:")?;
        format::print_text(concat!(
            "  ",
            cmd!("status"),
            "              — check node health"
        ))?;
        format::print_text(concat!(
            "  ",
            cmd!("community create"),
            "    — create a community"
        ))?;
        format::print_text(concat!(
            "  ",
            cmd!("friend add"),
            "          — add a friend"
        ))
    }
}

/// `unlock`: pick the identity (`--identity`, or the only one on the
/// device) and open it: with the keyring or the SSH agent when one is
/// enrolled, else with the passphrase. A passphrase file names its own factor.
pub async fn cmd_unlock(
    args: &UnlockArgs,
    client: &DaemonClient,
    mode: OutputMode,
) -> anyhow::Result<()> {
    let identity = match &args.identity {
        Some(identity) => identity.clone(),
        None => only_identity(client).await?,
    };
    let by_factor = if args.passphrase_file.is_some() {
        None
    } else {
        unlock::proof(client, &identity)
            .await
            .unwrap_or_else(|why| {
                format::eprint_line(&format!("{why}; using the passphrase"));
                None
            })
    };
    let proof = if let Some(proof) = by_factor {
        proof
    } else {
        let file = args.passphrase_file.as_deref();
        let passphrase = helpers::read_passphrase("Passphrase", file)?;
        UnlockProof::Passphrase(passphrase.as_str().into())
    };
    shown(client, identity::Unlock { identity, proof }, mode).await
}

/// The device's one identity, or an error that says what to do.
async fn only_identity(client: &DaemonClient) -> anyhow::Result<String> {
    let listed = helpers::ask(client, identity::List).await?;
    let keys: Vec<String> = listed.into_iter().map(|e| e.public_key).collect();
    match keys.as_slice() {
        [only] => Ok(only.clone()),
        [] => Err(anyhow::anyhow!(concat!(
            "no identity on this device — create one with: ",
            cmd!("init")
        ))),
        _ => Err(anyhow::anyhow!(concat!(
            "this device holds several identities — name one with --identity (see: ",
            cmd!("identity list"),
            ")"
        ))),
    }
}

/// `lock`: take the daemon offline and drop the identity's keys.
pub async fn cmd_lock(client: &DaemonClient, mode: OutputMode) -> anyhow::Result<()> {
    done(client, identity::Lock, mode, "Locked.").await
}

/// `logout`: go offline and close the identity.
pub async fn cmd_logout(client: &DaemonClient, mode: OutputMode) -> anyhow::Result<()> {
    done(client, identity::Logout, mode, "Logged out.").await
}

/// Write the unlocked identity's archive to `path`, owner-only.
async fn export_identity(
    client: &DaemonClient,
    path: &Path,
    passphrase_file: Option<&Path>,
) -> anyhow::Result<()> {
    let passphrase = helpers::read_passphrase("Passphrase", passphrase_file)?;
    export_with(client, path, &passphrase).await
}

/// [`export_identity`], its passphrase already read.
async fn export_with(
    client: &DaemonClient,
    path: &Path,
    passphrase: &zeroize::Zeroizing<String>,
) -> anyhow::Result<()> {
    // The same passphrase is the Protected review's proof.
    helpers::offer_passphrase(passphrase.clone());
    let exported = helpers::ask(
        client,
        identity::Export {
            passphrase: passphrase.as_str().into(),
        },
    )
    .await?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(&exported.archive)
        .map_err(|e| anyhow::anyhow!("the daemon's archive is not base64: {e}"))?;
    write_private(path, &bytes)?;
    format::print_text(&format!("Exported to {}", path.display()))
}

/// Install the identity archive at `path` (it stays locked).
async fn import_identity(
    client: &DaemonClient,
    path: &Path,
    passphrase_file: Option<&Path>,
    mode: OutputMode,
) -> anyhow::Result<()> {
    let bytes =
        std::fs::read(path).map_err(|e| anyhow::anyhow!("cannot read {}: {e}", path.display()))?;
    let passphrase = helpers::read_passphrase("Passphrase of the archive", passphrase_file)?;
    shown(
        client,
        identity::Import {
            archive: base64::engine::general_purpose::STANDARD.encode(bytes),
            passphrase: passphrase.as_str().into(),
        },
        mode,
    )
    .await
}

/// Write `bytes` to a new file at `path`, owner-only.
fn write_private(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|e| anyhow::anyhow!("cannot create {}: {e}", path.display()))?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

pub async fn dispatch(
    cmd: &IdentityCmd,
    client: &DaemonClient,
    mode: OutputMode,
) -> anyhow::Result<()> {
    match cmd {
        IdentityCmd::Show => shown(client, identity::Show, mode).await,
        IdentityCmd::List => shown(client, identity::List, mode).await,
        IdentityCmd::Ssh(cmd) => crate::factors::ssh(cmd, client, mode).await,
        IdentityCmd::Keyring(cmd) => crate::factors::keyring(cmd, client, mode).await,
        IdentityCmd::Rotate { passphrase_file } => {
            let passphrase = helpers::read_passphrase("Passphrase", passphrase_file.as_deref())?;
            // The same passphrase is the Protected review's proof.
            helpers::offer_passphrase(passphrase.clone());
            let rotate = identity::Rotate {
                passphrase: passphrase.as_str().into(),
            };
            shown(client, rotate, mode).await
        }
        IdentityCmd::Delete {
            identity,
            passphrase_file,
        } => {
            // Protected: the Host asks for the identity's passphrase.
            helpers::set_passphrase_file(passphrase_file.clone());
            let delete = identity::Delete {
                identity: identity.clone(),
            };
            done(client, delete, mode, "Deleted.").await
        }
        IdentityCmd::Export {
            path,
            passphrase_file,
        } => export_identity(client, path, passphrase_file.as_deref()).await,
        IdentityCmd::Import {
            path,
            passphrase_file,
        } => import_identity(client, path, passphrase_file.as_deref(), mode).await,
    }
}

pub async fn dispatch_export(
    cmd: &ExportCmd,
    client: &DaemonClient,
    _mode: OutputMode,
) -> anyhow::Result<()> {
    match cmd {
        ExportCmd::Identity {
            path,
            passphrase_file,
        } => export_identity(client, path, passphrase_file.as_deref()).await,
        ExportCmd::Friends { path } => {
            let friends = helpers::ask(client, rekindle_ipc::protocol::friend::List).await?;
            export_json(path, &friends)
        }
        ExportCmd::Communities { path } => {
            export_json(path, &crate::community_ref::list(client).await?)
        }
    }
}

/// Write `value` to a new file at `path`, owner-only: who we know, and
/// where we meet, is ours to share.
fn export_json<T: serde::Serialize + ?Sized>(path: &Path, value: &T) -> anyhow::Result<()> {
    write_private(path, &serde_json::to_vec_pretty(value)?)?;
    format::print_text(&format!("Exported to {}", path.display()))
}

pub async fn dispatch_import(
    cmd: &ImportCmd,
    client: &DaemonClient,
    mode: OutputMode,
) -> anyhow::Result<()> {
    match cmd {
        ImportCmd::Identity {
            path,
            passphrase_file,
        } => import_identity(client, path, passphrase_file.as_deref(), mode).await,
    }
}
