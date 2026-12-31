//! Shared utility functions used across CLI command modules.
//!
//! Every function here is a boundary-layer primitive: input validation,
//! output formatting, TTY detection, tracing initialization, and secret
//! handling. No business logic — that lives in command modules.

use std::io::IsTerminal;
use std::path::{Path, PathBuf};

use anyhow::Context;
use rekindle_types::image_kind::ImageKind;

/// The identity registry, in the data root's `state` directory
/// (`rekindle_utils::paths::DataRoot`). Resolved only; the daemon writes it.
pub fn registry_path() -> anyhow::Result<PathBuf> {
    Ok(rekindle_utils::paths::DataRoot::resolve()?.registry())
}

/// The daemon's Veilid storage directory in the data root, or
/// `override_path`. Resolved only; the daemon creates it.
pub fn storage_dir(override_path: Option<&Path>) -> anyhow::Result<PathBuf> {
    if let Some(p) = override_path {
        return Ok(p.to_path_buf());
    }
    Ok(rekindle_utils::paths::DataRoot::resolve()?.veilid())
}

// ── Input Sanitization ──────────────────────────────────────────────────

/// Validate a display name.
///
/// Rules:
/// - 1-64 characters after trimming whitespace
/// - No control characters
/// - No leading/trailing whitespace (trimmed automatically)
pub fn validate_display_name(name: &str) -> anyhow::Result<String> {
    let trimmed = name.trim().to_string();
    if trimmed.is_empty() {
        anyhow::bail!("display name cannot be empty");
    }
    if trimmed.len() > 64 {
        anyhow::bail!("display name too long ({} chars, max 64)", trimmed.len());
    }
    if trimmed.chars().any(char::is_control) {
        anyhow::bail!("display name cannot contain control characters");
    }
    Ok(trimmed)
}

/// Validate a community or channel name.
///
/// Rules:
/// - 1-100 characters
/// - No control characters
/// - Alphanumeric, hyphens, underscores, spaces allowed
pub fn validate_name(name: &str, label: &str) -> anyhow::Result<String> {
    let trimmed = name.trim().to_string();
    if trimmed.is_empty() {
        anyhow::bail!("{label} name cannot be empty");
    }
    if trimmed.len() > 100 {
        anyhow::bail!("{label} name too long ({} chars, max 100)", trimmed.len());
    }
    if trimmed.chars().any(char::is_control) {
        anyhow::bail!("{label} name cannot contain control characters");
    }
    Ok(trimmed)
}

// ── TTY-Aware Prompts ───────────────────────────────────────────────────
//
// clig.dev: prompt only when stdin is a terminal, never when `--no-input`
// is passed; otherwise fail and name the flag that supplies the input.

/// Global `--no-input` flag, set once at startup.
static NO_INPUT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Disable every prompt. Called once from `main.rs` for `--no-input`.
pub fn set_no_input(no_input: bool) {
    NO_INPUT.store(no_input, std::sync::atomic::Ordering::Relaxed);
}

/// Whether a prompt may be shown: stdin is a terminal and `--no-input`
/// was not passed.
fn interactive() -> bool {
    !NO_INPUT.load(std::sync::atomic::Ordering::Relaxed) && std::io::stdin().is_terminal()
}

/// A yes/no prompt, default No. Without a terminal it is an error naming
/// `flag`, the non-interactive way to answer.
fn ask_yes_no(prompt: &str, flag: &str) -> anyhow::Result<bool> {
    if !interactive() {
        anyhow::bail!("confirmation needed and there is no terminal to ask on: pass {flag}");
    }
    dialoguer::Confirm::new()
        .with_prompt(prompt)
        .default(false)
        .interact()
        .context("failed to read confirmation")
}

/// A typed answer. Without a terminal it is an error naming `flag`.
fn ask_text(prompt: &str, flag: &str) -> anyhow::Result<String> {
    if !interactive() {
        anyhow::bail!("confirmation needed and there is no terminal to ask on: pass {flag}");
    }
    dialoguer::Input::new()
        .with_prompt(prompt)
        .interact_text()
        .context("failed to read confirmation")
}

/// The text in the file at `path`, or on stdin for `-`. It can hold a
/// secret, so it is wiped when it is dropped.
pub fn read_text(path: &Path) -> anyhow::Result<zeroize::Zeroizing<String>> {
    let mut text = zeroize::Zeroizing::new(String::new());
    if path == Path::new("-") {
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut text)
            .context("cannot read stdin")?;
    } else {
        let mut file =
            std::fs::File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
        std::io::Read::read_to_string(&mut file, &mut text)
            .with_context(|| format!("cannot read {}", path.display()))?;
    }
    Ok(text)
}

/// The largest picture file read: the bus's frame.
const MAX_PICTURE_FILE: u64 = rekindle_ipc::framing::MAX_APP_FRAME as u64;

/// The picture in `file` and the kind its extension declares; the Host
/// decodes it as that kind only.
///
/// # Errors
/// The file is too large, is not named as a picture, or cannot be read.
pub fn read_picture(file: &Path) -> anyhow::Result<(Vec<u8>, ImageKind)> {
    let shown = file.display();
    let kind = file
        .extension()
        .and_then(|e| e.to_str())
        .and_then(ImageKind::from_extension)
        .with_context(|| format!("{shown} is not a .png, .jpg, .jpeg or .gif file"))?;
    let size = std::fs::metadata(file)
        .with_context(|| format!("cannot open {shown}"))?
        .len();
    if size > MAX_PICTURE_FILE {
        anyhow::bail!("{shown} is {size} bytes; at most {MAX_PICTURE_FILE}");
    }
    let image = std::fs::read(file).with_context(|| format!("cannot read {shown}"))?;
    Ok((image, kind))
}

/// Read a passphrase (clig.dev: never from a flag value or the
/// environment). From `file` when given (`-` is stdin), otherwise from a
/// terminal prompt with echo off. Refuses an empty passphrase.
pub fn read_passphrase(
    prompt: &str,
    file: Option<&Path>,
) -> anyhow::Result<zeroize::Zeroizing<String>> {
    let pass = match file {
        Some(path) => {
            let buf = read_text(path)?;
            // One trailing line ending is the file's, not the passphrase's.
            let trimmed = buf
                .strip_suffix("\r\n")
                .or_else(|| buf.strip_suffix('\n'))
                .unwrap_or(&buf);
            zeroize::Zeroizing::new(trimmed.to_owned())
        }
        None if interactive() => zeroize::Zeroizing::new(
            dialoguer::Password::new()
                .with_prompt(prompt)
                .interact()
                .context("failed to read the passphrase")?,
        ),
        None => anyhow::bail!(
            "a passphrase is needed and there is no terminal to ask on: \
             pass --passphrase-file <PATH> (or - for stdin)"
        ),
    };
    if pass.is_empty() {
        anyhow::bail!("empty passphrase — refusing to proceed");
    }
    Ok(pass)
}

/// Prompt for a display name interactively, or use the provided value.
///
/// If `provided` is `Some`, validates and returns it.
/// If `None` and stdin is a TTY, prompts the user.
/// If `None` and stdin is piped, returns an error.
pub fn resolve_display_name(provided: Option<&str>) -> anyhow::Result<String> {
    if let Some(name) = provided {
        return validate_display_name(name);
    }

    if !interactive() {
        anyhow::bail!(
            "a display name is needed and there is no terminal to ask on: pass --display-name <NAME>"
        );
    }

    let name: String = dialoguer::Input::new()
        .with_prompt("Display name")
        .interact_text()
        .context("failed to read display name")?;

    validate_display_name(&name)
}

#[path = "helpers/prove.rs"]
mod prove;

pub use prove::{ask, offer_passphrase, send, set_passphrase_file, set_proof_flags};

/// Send `request` (proving it when the host asks) and print its answer:
/// the whole command for a family with one request per subcommand
/// (`rekindle skin …`, `rekindle transfer …`).
///
/// # Errors
/// The request failed or was refused, or its answer could not be printed.
pub async fn send_and_print(
    client: &rekindle_client::DaemonClient,
    request: rekindle_ipc::protocol::IpcRequest,
    mode: crate::output::OutputMode,
) -> anyhow::Result<()> {
    let value = send(client, request).await?;
    crate::output::format::print_structured(&value, mode)
}

/// Ask `request` (proving it when the Host asks) and print its own answer.
///
/// # Errors
/// The request failed or was refused, or its answer could not be printed.
pub async fn ask_and_print<R: rekindle_ipc::protocol::Request>(
    client: &rekindle_client::DaemonClient,
    request: R,
    mode: crate::output::OutputMode,
) -> anyhow::Result<()> {
    crate::output::format::print_structured(&ask(client, request).await?, mode)
}

#[cfg(test)]
#[path = "helpers/tests.rs"]
mod tests;
