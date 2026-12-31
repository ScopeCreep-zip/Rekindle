//! The fields of a request about followed threads.

use rekindle_ipc::protocol::FollowingRequest;

use super::{community, hex16, page, Checked};

pub(super) fn check(request: &FollowingRequest) -> Checked {
    match request {
        FollowingRequest::ThreadFollow(follow) => {
            community(&follow.community)?;
            hex16(&follow.thread_id, "thread id")
        }
        FollowingRequest::ThreadsFollowed(followed) => page(followed.limit),
    }
}
