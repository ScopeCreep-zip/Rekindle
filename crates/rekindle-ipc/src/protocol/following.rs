//! The threads the user follows, carried as `IpcRequest::Following`. What
//! someone follows is theirs: no agent asks, and no log names a thread.

use rekindle_types::history_place::{HistoryCursor, HistoryPage};
use rekindle_types::thread::FollowedThread;

use super::request::{domain, request};

request! {
    /// Follow a thread, or stop.
    ThreadFollow { community: String, thread_id: String, following: bool },
    "ThreadFollow", Write, Authenticated, None => ()
}

impl std::fmt::Debug for ThreadFollow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ThreadFollow")
            .field("following", &self.following)
            .finish_non_exhaustive()
    }
}

request! {
    /// The followed threads of every community, by their last reply: the
    /// newest `limit`, only those that stand before `before` when given.
    ThreadsFollowed { limit: u32, before: Option<HistoryCursor> },
    "ThreadsFollowed", Query, Authenticated, None => HistoryPage<FollowedThread>
}

impl std::fmt::Debug for ThreadsFollowed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ThreadsFollowed")
            .field("limit", &self.limit)
            .field("older", &self.before.is_some())
            .finish()
    }
}

domain! {
    /// A request about followed threads. The order is the wire: a request is
    /// added at the end.
    FollowingRequest in Following {
        ThreadFollow,
        ThreadsFollowed,
    }
}
