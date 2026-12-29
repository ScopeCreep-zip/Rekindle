//! `Debug` for the on-screen request.

use crate::protocol::UnreadRequest;

impl std::fmt::Debug for UnreadRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MembersOnScreen { community, members } => f
                .debug_struct("MembersOnScreen")
                .field("community", community)
                .field("members", &members.len())
                .finish(),
        }
    }
}
