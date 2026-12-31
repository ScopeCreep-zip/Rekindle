//! `rekindle api session`: a script's calls and what it hears, over one
//! connection, a line of JSON each. Calls run one after the other in the
//! order they came; events are printed between and during them.
//!
//! What the Host holds for review goes to the script as data. It is never
//! shown as a prompt, which only the Host's own review may look like.

use rekindle_client::DaemonClient;
use rekindle_ipc::api::{self, API_VERSION};
use rekindle_types::subscription_events::{StreamFrame, SubscriptionFilter};
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt as _, BufReader};
use tokio::sync::mpsc;
use zeroize::Zeroizing;

use crate::api::{failure, outcome};
use crate::output::format::print_jsonl;
use crate::watch::{self, Heard};

/// One line a script writes.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Call<'a> {
    /// Whatever the script tells its calls apart by.
    id: Value,
    method: String,
    /// Kept as written: it can hold a secret.
    #[serde(borrow, default)]
    input: Option<&'a RawValue>,
}

/// Run until the script closes its end.
///
/// # Errors
/// The daemon stops, the connection closed, the event stream was reset, or
/// stdout is gone.
pub async fn run(client: &DaemonClient, events: bool) -> anyhow::Result<()> {
    let mut events = if events {
        Some(watch::subscribe(client, vec![SubscriptionFilter::all()]).await?)
    } else {
        None
    };
    print_jsonl(&json!({ "version": API_VERSION }))?;
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    loop {
        let line = tokio::select! {
            line = lines.next_line() => match line? {
                Some(line) => Zeroizing::new(line),
                None => return Ok(()),
            },
            frame = next_frame(&mut events) => {
                print_heard(frame)?;
                continue;
            }
        };
        if line.trim().is_empty() {
            continue;
        }
        let answered = answer(client, &line);
        tokio::pin!(answered);
        loop {
            tokio::select! {
                reply = &mut answered => {
                    print_jsonl(&reply)?;
                    break;
                }
                frame = next_frame(&mut events) => print_heard(frame)?,
            }
        }
    }
}

/// The next frame; never, when no events were asked for.
async fn next_frame(events: &mut Option<mpsc::Receiver<StreamFrame>>) -> Option<StreamFrame> {
    match events {
        Some(events) => events.recv().await,
        None => std::future::pending().await,
    }
}

/// Print an event. A daemon that stops fails the script, whose calls go
/// nowhere from then on.
fn print_heard(frame: Option<StreamFrame>) -> anyhow::Result<()> {
    match watch::heard(frame)? {
        Heard::Event(sequenced) => print_jsonl(&sequenced),
        Heard::Nothing => Ok(()),
        Heard::End => anyhow::bail!("the daemon is stopping"),
    }
}

/// The line that answers `line`.
async fn answer(client: &DaemonClient, line: &str) -> Value {
    let Ok(call) = serde_json::from_str::<Call<'_>>(line) else {
        let why = anyhow::anyhow!("this line is no call: it takes id, method and input");
        return json!({ "id": Value::Null, "error": failure(&why) });
    };
    let result = match api::request(&call.method, call.input.map(RawValue::get)) {
        Ok(request) => outcome(client, request).await,
        Err(e) => Err(e.into()),
    };
    match result {
        Ok(result) => json!({ "id": call.id, "result": result }),
        Err(e) => json!({ "id": call.id, "error": failure(&e) }),
    }
}

#[cfg(test)]
#[path = "api_session_tests.rs"]
mod tests;
