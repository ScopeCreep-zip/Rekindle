//! The threads the user follows, carried as `IpcRequest::Following`.

use rekindle_types::history_place::HistoryCursor;
use serde::{Deserialize, Serialize};

use crate::message::SecurityLevel;
use crate::protocol::Lane;

/// A request about followed threads.
#[derive(Clone, Serialize, Deserialize)]
pub enum FollowingRequest {
    /// Follow a thread, or stop.
    ThreadFollow {
        community: String,
        thread_id: String,
        following: bool,
    },
    /// The followed threads of every community, by their last reply: the
    /// newest `limit`, only those that stand before `before` when given.
    /// Answered with a `HistoryPage` of `FollowedThread`.
    ThreadsFollowed {
        limit: u32,
        before: Option<HistoryCursor>,
    },
}

impl FollowingRequest {
    pub(crate) fn class(&self) -> (&'static str, Lane, SecurityLevel) {
        let (name, lane) = match self {
            Self::ThreadFollow { .. } => ("ThreadFollow", Lane::Write),
            Self::ThreadsFollowed { .. } => ("ThreadsFollowed", Lane::Query),
        };
        (name, lane, SecurityLevel::Authenticated)
    }
}

/// Which threads someone follows reaches no log.
impl std::fmt::Debug for FollowingRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut shown = f.debug_struct(self.class().0);
        match self {
            Self::ThreadFollow { following, .. } => shown.field("following", following),
            Self::ThreadsFollowed { limit, before } => shown
                .field("limit", limit)
                .field("older", &before.is_some()),
        };
        shown.finish_non_exhaustive()
    }
}
