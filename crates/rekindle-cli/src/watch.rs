//! Streaming commands: subscribe, print each matching event, stop on
//! Ctrl-C (`channel watch`, `community watch`, `dm watch`,
//! `voice join --watch`).
//!
//! Text mode prints one line per event; `--format json|jsonl` and
//! `--script` print each event as one JSON line, for pipelines.

use rekindle_client::DaemonClient;
use rekindle_types::subscription_events::{
    Sequenced, StreamFrame, SubscriptionEvent, SubscriptionFilter,
};
use tokio::sync::mpsc;

use crate::output::{format, OutputMode};

/// Subscribe with `filters` and print every event `render` accepts until
/// Ctrl-C. `render` returns the text line for an event it wants shown.
///
/// # Errors
/// The subscription is refused, or the daemon connection closes.
pub async fn stream(
    client: &DaemonClient,
    filters: Vec<SubscriptionFilter>,
    mode: OutputMode,
    render: impl FnMut(&SubscriptionEvent) -> Option<String>,
) -> anyhow::Result<()> {
    let events = subscribe(client, filters).await?;
    print_events(events, mode, render).await
}

pub(crate) async fn subscribe(
    client: &DaemonClient,
    filters: Vec<SubscriptionFilter>,
) -> anyhow::Result<mpsc::Receiver<StreamFrame>> {
    let events = client
        .take_event_receiver()
        .ok_or_else(|| anyhow::anyhow!("this connection's event stream is already in use"))?;
    client.subscribe(filters, None).await?;
    Ok(events)
}

/// What a frame of the stream is to a command that prints events.
pub(crate) enum Heard {
    Event(Box<Sequenced>),
    Nothing,
    /// The daemon is stopping, and the command ends with it.
    End,
}

/// # Errors
/// The connection closed, or the stream was reset: a command keeps no state
/// to reload (plan D3.2).
pub(crate) fn heard(frame: Option<StreamFrame>) -> anyhow::Result<Heard> {
    match frame {
        None => anyhow::bail!("the daemon closed the connection"),
        Some(StreamFrame::Event(sequenced)) => Ok(Heard::Event(sequenced)),
        Some(StreamFrame::InvalidSession) => anyhow::bail!(
            "the event stream was reset (the identity was locked, or this command fell \
             behind); run it again"
        ),
        Some(StreamFrame::Resumed(_)) => Ok(Heard::Nothing),
        Some(StreamFrame::HostStopping { reason }) => {
            tracing::info!(?reason, "the daemon is stopping");
            Ok(Heard::End)
        }
    }
}

pub(crate) async fn print_events(
    mut events: mpsc::Receiver<StreamFrame>,
    mode: OutputMode,
    mut render: impl FnMut(&SubscriptionEvent) -> Option<String>,
) -> anyhow::Result<()> {
    loop {
        // Biased, Ctrl-C first: an interrupt beside a queued event stops
        // the watch at once; a busy stream cannot hold Ctrl-C off.
        tokio::select! {
            biased;
            interrupt = tokio::signal::ctrl_c() => {
                interrupt?;
                return Ok(());
            }
            frame = events.recv() => {
                let event = match heard(frame)? {
                    Heard::Event(sequenced) => sequenced.event,
                    Heard::Nothing => continue,
                    Heard::End => return Ok(()),
                };
                let Some(line) = render(&event) else { continue };
                if mode.is_structured() {
                    format::print_jsonl(&event)?;
                } else {
                    format::print_text(&line)?;
                }
            }
        }
    }
}
