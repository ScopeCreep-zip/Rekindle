//! Rendering and proving the host's intent reviews (plan D3.4, U1.7;
//! ADR 0019). The CLI sends every request as it is; when the host's gate
//! holds one it answers `IntentRequired`, and [`send`] renders the review
//! and commits it with the proof its class asks for. The CLI never decides
//! whether to ask.
//!
//! Proofs: Commit is a y/N prompt (default No) or `--yes`; Acknowledge
//! states the fact, then `yes` typed or `--confirm=<subject>`; TypeSubject
//! is the subject's name typed or `--confirm=<subject>`; Passphrase comes
//! from the passphrase reader (a terminal, `--passphrase-file`, stdin;
//! never a flag value or the environment). `--yes` never satisfies a
//! trust-changing, destructive or protected review, and without a terminal
//! a missing proof is an error naming the flag.

use std::path::PathBuf;

use anyhow::Context;
use rekindle_client::{review, ClientError, DaemonClient, Ran};
use rekindle_ipc::protocol::{IpcRequest, Request};
use rekindle_types::intent::{IntentProof, IntentReview, ProofRequired, Reversibility};
use zeroize::Zeroizing;

/// What the command line offers as proof.
#[derive(Default)]
struct Flags {
    yes: bool,
    confirm: Option<String>,
    passphrase_file: Option<PathBuf>,
    /// A passphrase the command already read for its request (rotate,
    /// export), so the user is not asked twice.
    passphrase: Option<Zeroizing<String>>,
    structured: bool,
}

static FLAGS: parking_lot::Mutex<Option<Flags>> = parking_lot::Mutex::new(None);

fn with_flags<T>(f: impl FnOnce(&mut Flags) -> T) -> T {
    let mut guard = FLAGS.lock();
    f(guard.get_or_insert_with(Flags::default))
}

/// The global proof flags (`--yes`, `--confirm`) and the output mode.
pub fn set_proof_flags(yes: bool, confirm: Option<String>, structured: bool) {
    with_flags(|flags| {
        flags.yes = yes;
        flags.confirm = confirm;
        flags.structured = structured;
    });
}

/// Where a passphrase proof is read from, for the command that takes one.
pub fn set_passphrase_file(path: Option<PathBuf>) {
    with_flags(|flags| flags.passphrase_file = path);
}

/// A passphrase the command already read, offered as the proof.
pub fn offer_passphrase(passphrase: Zeroizing<String>) {
    with_flags(|flags| flags.passphrase = Some(passphrase));
}

/// Send `request`; if the host holds it for review, render the review,
/// prove it and commit, as often as the host asks again (a fact changed).
///
/// # Errors
/// The request failed or was refused, or the proof could not be given.
pub async fn send(client: &DaemonClient, request: IpcRequest) -> anyhow::Result<serde_json::Value> {
    run(client, request).await.map(|ran| ran.data)
}

/// [`send`], with all that the Host said of the run.
async fn run(client: &DaemonClient, request: IpcRequest) -> anyhow::Result<Ran> {
    let mut answer = client.request_outcome(request).await;
    let mut reviewed = false;
    loop {
        match answer {
            Ok(ran) => {
                render_reversibility(&ran, reviewed, client.now_ms());
                return Ok(ran);
            }
            Err(ClientError::IntentRequired(review)) => {
                reviewed = true;
                let proof = prove(&review)?;
                answer = client.commit_intent(review.intent_id, proof).await;
            }
            Err(e) => return Err(e.into()),
        }
    }
}

/// [`send`] a request that is a type, and read its own answer.
///
/// # Errors
/// As [`send`], or this CLI and the Host were built from different sources.
pub async fn ask<R: Request>(client: &DaemonClient, request: R) -> anyhow::Result<R::Answer> {
    Ok(run(client, request.into()).await?.answer::<R>()?)
}

/// Render `review` and obtain the proof it asks for.
fn prove(review: &IntentReview) -> anyhow::Result<IntentProof> {
    render(review)?;
    let subject = review.subject.typed_name().to_owned();
    let (yes, confirm, passphrase_file, offered) = with_flags(|flags| {
        (
            flags.yes,
            flags.confirm.clone(),
            flags.passphrase_file.clone(),
            flags.passphrase.clone(),
        )
    });
    match review.proof {
        ProofRequired::None => Ok(IntentProof::Commit),
        ProofRequired::Commit => {
            if yes || super::ask_yes_no(&format!("{}?", review::title(review)), "--yes")? {
                Ok(IntentProof::Commit)
            } else {
                anyhow::bail!("cancelled")
            }
        }
        ProofRequired::Acknowledge => {
            if confirm.as_deref() == Some(subject.as_str()) {
                return Ok(IntentProof::Acknowledged);
            }
            let typed = super::ask_text(
                "Type \"yes\" to acknowledge",
                &format!("--confirm={subject}"),
            )?;
            if typed.trim() == "yes" {
                Ok(IntentProof::Acknowledged)
            } else {
                anyhow::bail!("cancelled")
            }
        }
        ProofRequired::TypeSubject => {
            if let Some(given) = confirm {
                return Ok(IntentProof::Typed(given));
            }
            let typed = super::ask_text(
                &format!("Type \"{subject}\" to confirm"),
                &format!("--confirm={subject}"),
            )?;
            Ok(IntentProof::Typed(typed.trim().to_owned()))
        }
        ProofRequired::Passphrase => match offered {
            Some(passphrase) => Ok(IntentProof::Passphrase(passphrase)),
            None => Ok(IntentProof::Passphrase(super::read_passphrase(
                "Passphrase to confirm",
                passphrase_file.as_deref(),
            )?)),
        },
    }
}

/// The review on stderr: as text, or as the JSON object with
/// `--output json`, so stdout keeps only the result.
fn render(review: &IntentReview) -> anyhow::Result<()> {
    use std::io::Write as _;
    let structured = with_flags(|flags| flags.structured);
    let mut err = std::io::stderr().lock();
    if structured {
        let json = serde_json::to_string(review).context("review did not serialize")?;
        writeln!(err, "{json}")?;
        return Ok(());
    }
    writeln!(err, "Confirm: {}", review::title(review))?;
    for statement in review::statements(review) {
        writeln!(err, "  - {statement}")?;
    }
    Ok(())
}

/// How a run can be taken back: after a review, and for a Routine run with
/// an undo. `now_ms` is the node's time, which the answer carried.
fn render_reversibility(ran: &Ran, reviewed: bool, now_ms: Option<u64>) {
    use std::io::Write as _;
    // An undo the host offers: the command that takes it, while it lasts.
    if let Some(undo) = &ran.undo {
        if !with_flags(|flags| flags.structured) {
            let within = now_ms.map_or_else(String::new, |now| {
                format!(" within {} s", undo.seconds_left(now))
            });
            let _ = writeln!(
                std::io::stderr(),
                "undo{within}: rekindle undo {}",
                undo.id.0
            );
        }
        return;
    }
    let Some(reversibility) = ran.reversibility else {
        return;
    };
    let worth = reviewed
        || matches!(
            reversibility,
            Reversibility::Undoable | Reversibility::ReversibleByInverse(_)
        );
    if worth && !with_flags(|flags| flags.structured) {
        let _ = writeln!(
            std::io::stderr(),
            "{}",
            review::reversibility(reversibility)
        );
    }
}
