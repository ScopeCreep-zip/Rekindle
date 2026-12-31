//! Sharing what was read with the identity's other devices.
//!
//! A page is written only when this device read something the page does not
//! say, so two devices that take turns settle. The Host says that the unread
//! count of a conversation changed; the first such change starts the wait, and
//! later ones join it.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Duration;

use rekindle_ipc::HostApi as _;
use rekindle_secrets::sync_key::SyncKey;
use rekindle_sync::{encode_read_page, merge_read_page, read_page_of};
use rekindle_transport::operations::reading;
use rekindle_types::cross_device_sync::{ReadStateEntry, READ_PAGES};
use rekindle_types::subscription_events::{
    StreamFrame, SubscriptionEvent, UnreadContext, UnreadIn,
};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::record::PersonalSyncRecordHandle;
use super::subkey_io::{read_json, write_subkey};
use crate::db_helpers::db_call;
use crate::state::AppState;

/// How long changes are gathered: a write goes to the network.
const GATHER: Duration = Duration::from_secs(30);

/// This device's side of the pages of one record.
struct Sharing {
    state: Arc<AppState>,
    handle: PersonalSyncRecordHandle,
    sync_key: SyncKey,
    /// Each page as the record last held it.
    known: HashMap<u32, Vec<ReadStateEntry>>,
    /// The pages that may have to be written.
    waiting: BTreeSet<u32>,
}

/// Share what is read for as long as the session lasts, beginning with what
/// was read on either side since the last one.
pub(super) async fn run(
    state: Arc<AppState>,
    handle: PersonalSyncRecordHandle,
    stop: CancellationToken,
) {
    let Some(secret) = crate::state_helpers::identity_secret(&state) else {
        return;
    };
    let mut sharing = Sharing {
        sync_key: SyncKey::from_master_secret(&secret[..]),
        state,
        handle,
        known: HashMap::new(),
        waiting: READ_PAGES.collect(),
    };
    drop(secret);
    tokio::select! {
        () = stop.cancelled() => {}
        ended = sharing.follow() => {
            if let Err(error) = ended {
                tracing::error!(%error, "what is read is no longer shared with other devices");
            }
        }
    }
}

impl Sharing {
    /// # Errors
    /// The Host is not running, or its event stream did not open.
    async fn follow(&mut self) -> Result<(), String> {
        loop {
            let host = self.state.host.current().ok_or("the host is not running")?;
            // Taken before the first exchange, so no change falls between.
            let mut events = host
                .subscribe(None)
                .await
                .map_err(|e| format!("the host's event stream did not open: {e}"))?;
            let mut due = Some(Instant::now());
            loop {
                let wake = async {
                    match due {
                        Some(due) => tokio::time::sleep_until(due).await,
                        None => std::future::pending().await,
                    }
                };
                tokio::select! {
                    frame = events.next() => match frame {
                        Some(StreamFrame::Event(sequenced)) => {
                            if let SubscriptionEvent::UnreadChanged(UnreadIn {
                                context: UnreadContext::Conversation(conversation),
                                ..
                            }) = &sequenced.event
                            {
                                self.waiting.insert(read_page_of(conversation));
                                due.get_or_insert_with(|| Instant::now() + GATHER);
                            }
                        }
                        Some(StreamFrame::Resumed(_)) => {}
                        Some(StreamFrame::HostStopping { .. }) => return Ok(()),
                        // Changes were missed: any page may have one.
                        Some(StreamFrame::InvalidSession) | None => {
                            self.waiting.extend(READ_PAGES);
                            break;
                        }
                    },
                    () = wake => {
                        self.exchange_waiting().await;
                        due = (!self.waiting.is_empty()).then(|| Instant::now() + GATHER);
                    }
                }
            }
            // A stream that ends at once must not be asked for in a circle.
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }

    /// Exchange each page that waits. One that failed goes on waiting.
    async fn exchange_waiting(&mut self) {
        let read = match self.read_here().await {
            Ok(read) => read,
            Err(error) => {
                tracing::warn!(%error, "what was read could not be loaded to share it");
                return;
            }
        };
        for page in std::mem::take(&mut self.waiting) {
            let ours = read.get(&page).map_or(&[][..], Vec::as_slice);
            if let Err(error) = self.exchange(page, ours).await {
                tracing::debug!(page, %error, "a page of what was read was not shared yet");
                self.waiting.insert(page);
            }
        }
    }

    /// What this device has read, by page.
    async fn read_here(&self) -> Result<HashMap<u32, Vec<ReadStateEntry>>, String> {
        let pool = self.state.db.current()?;
        let owner = self.handle.owner_key.clone();
        let all = db_call(&pool, move |conn| {
            rekindle_db::repo::read_positions::all(conn, &owner)
        })
        .await?;
        let mut pages: HashMap<u32, Vec<ReadStateEntry>> = HashMap::new();
        for (conversation, position) in all {
            pages
                .entry(read_page_of(&conversation))
                .or_default()
                .push(ReadStateEntry {
                    conversation,
                    position,
                });
        }
        Ok(pages)
    }

    /// Join `ours` with what the record holds on `page`: take in what is new
    /// there, and write what is new here.
    ///
    /// # Errors
    /// The page could not be read, taken in or written.
    async fn exchange(&mut self, page: u32, ours: &[ReadStateEntry]) -> Result<(), String> {
        if let Some(known) = self.known.get(&page) {
            if merge_read_page(ours, known) == *known {
                return Ok(());
            }
        }
        let theirs: Vec<ReadStateEntry> =
            read_json(&self.state, &self.handle, page, &self.sync_key)
                .await?
                .unwrap_or_default();
        let merged = merge_read_page(ours, &theirs);
        if merge_read_page(&theirs, &[]) != merged {
            let (encoded, left_out) =
                encode_read_page(merged.clone()).map_err(|e| format!("encode: {e}"))?;
            if left_out > 0 {
                tracing::warn!(page, left_out, "conversations did not fit on their page");
            }
            write_subkey(&self.state, &self.handle, page, &self.sync_key, &encoded).await?;
        }
        if !theirs.is_empty() {
            let host = self.state.host.current().ok_or("the host is not running")?;
            reading::join(host.friend_host().as_ref(), theirs)
                .await
                .map_err(|e| e.to_string())?;
        }
        // One left out counts as known, so that it is not tried without end.
        self.known.insert(page, merged);
        Ok(())
    }
}
