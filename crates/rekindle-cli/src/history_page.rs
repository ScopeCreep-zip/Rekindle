//! A page of history as every history command shows it: a channel's, a
//! friend's and a group's. Each page says how to ask for the one before it,
//! so nobody has to put a cursor together by hand.

use rekindle_types::dto::channel_message::ChannelMessageView;
use rekindle_types::dto::dm::DmMessage;
use rekindle_types::history_place::{HistoryCursor, HistoryPage, HistoryPlace};
use serde::de::DeserializeOwned;
use serde::Serialize;

/// A message that knows where it stands.
pub trait Placed {
    fn place(&self) -> &HistoryPlace;
}

impl Placed for ChannelMessageView {
    fn place(&self) -> &HistoryPlace {
        &self.place
    }
}

impl Placed for DmMessage {
    fn place(&self) -> &HistoryPlace {
        &self.place
    }
}

/// The messages asked for, oldest first.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct ShownPage<T> {
    pub messages: Vec<T>,
    /// What `--before` takes to read the page before this one; `None` when
    /// this one is empty, so nothing is older.
    pub older: Option<HistoryCursor>,
}

/// Read the Host's `answer` to a history request that is not a type with
/// an answer of its own yet (a channel's, a group's).
///
/// # Errors
/// The answer is not a page, or as [`shown`].
pub fn read<T: DeserializeOwned + Placed>(
    answer: serde_json::Value,
) -> anyhow::Result<ShownPage<T>> {
    shown(serde_json::from_value(answer)?)
}

/// The Host's `page` as a history command shows it.
///
/// # Errors
/// The history was replaced since the cursor was given.
pub fn shown<T: Placed>(page: HistoryPage<T>) -> anyhow::Result<ShownPage<T>> {
    match page {
        HistoryPage::Messages { epoch, messages } => {
            let older = messages.first().map(|oldest: &T| HistoryCursor {
                epoch,
                place: oldest.place().clone(),
            });
            Ok(ShownPage { messages, older })
        }
        HistoryPage::Reset => Err(anyhow::anyhow!(
            "the history was replaced since that page was read; run it again without --before"
        )),
    }
}

impl<T: Placed> ShownPage<T> {
    /// Only what was written at `since` (milliseconds) or later. A page holds
    /// the newest messages in order of time, so once one is left out, no page
    /// before it has any.
    #[must_use]
    pub fn since(mut self, since: Option<u64>) -> Self {
        if let Some(since) = since {
            let all = self.messages.len();
            self.messages
                .retain(|message| message.place().time.wall_ms >= since);
            if self.messages.len() < all {
                self.older = None;
            }
        }
        self
    }
}

/// The value of `--since`, as milliseconds: those, an RFC 3339 time, or a day
/// or a time without a zone, which is where the user is.
///
/// # Errors
/// `text` is none of these.
pub fn parse_since(text: &str) -> Result<u64, String> {
    use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone};
    if let Ok(ms) = text.parse() {
        return Ok(ms);
    }
    let here = |time: NaiveDateTime| {
        // An hour that the clocks repeat begins at its first turn.
        let time = Local.from_local_datetime(&time).earliest()?;
        Some(time.timestamp_millis())
    };
    let ms = DateTime::parse_from_rfc3339(text)
        .map(|time| time.timestamp_millis())
        .ok()
        .or_else(|| here(text.parse().ok()?))
        .or_else(|| here(text.parse::<NaiveDate>().ok()?.and_hms_opt(0, 0, 0)?));
    ms.and_then(|ms| u64::try_from(ms).ok())
        .ok_or_else(|| "want 2026-12-28, 2026-12-28T14:30:00, or milliseconds".to_owned())
}

/// The value of `--before`: the `older` of an earlier page, as it was printed.
///
/// # Errors
/// `text` is not a cursor.
pub fn parse_cursor(text: &str) -> Result<HistoryCursor, String> {
    serde_json::from_str(text)
        .map_err(|_| "want the \"older\" value of an earlier page, as JSON".to_owned())
}

/// The line under a page read in text mode: the arguments for the one before
/// it, quoted for a shell. A quote inside is written as its JSON escape, so
/// nothing in a cursor can end the quoting early.
///
/// # Errors
/// The cursor could not be written.
pub fn older_line(older: &HistoryCursor) -> anyhow::Result<String> {
    let cursor = serde_json::to_string(older)?.replace('\'', "\\u0027");
    Ok(format!("── older: --before '{cursor}' ──"))
}

#[cfg(test)]
#[path = "history_page_tests.rs"]
mod tests;
