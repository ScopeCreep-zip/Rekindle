//! The fields of a request about followed threads.

use rekindle_ipc::protocol::FollowingRequest;

use super::{community, hex16, page, Checked};

pub(super) fn check(request: &FollowingRequest) -> Checked {
    match request {
        FollowingRequest::ThreadFollow {
            community: c,
            thread_id,
            following: _,
        } => community(c).and_then(|()| hex16(thread_id, "thread id")),
        FollowingRequest::ThreadsFollowed { limit, before: _ } => page(*limit),
    }
}
