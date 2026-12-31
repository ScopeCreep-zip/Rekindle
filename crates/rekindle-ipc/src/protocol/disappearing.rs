//! The disappearing-message timer (plan E7.1), carried as
//! `IpcRequest::Disappearing`. `conversation` is a friend's key for our DM
//! with them, or a group's 32-hex id for that group DM: the timer is the
//! conversation's, whichever kind it is.

use rekindle_types::dto::dm::DisappearingTimerView;

use super::request::{domain, request};
use super::AgentCapability::{ImHistory, ImWrite};

request! {
    /// Set the timer of `conversation` to `seconds` (0 = off, at most four
    /// weeks). Every other member is told and every window shows the notice.
    #[derive(Debug)]
    Set { conversation: String, seconds: u32 },
    "DisappearingSet", Write, Authenticated, Some(ImWrite) => ()
}

request! {
    /// The timer `conversation` carries now (0 = off), with the presets the
    /// chat window's timer control offers.
    #[derive(Debug)]
    Get { conversation: String },
    "DisappearingGet", Query, Authenticated, Some(ImHistory) => DisappearingTimerView
}

domain! {
    /// A timer request. The order is the wire: a request is added at the
    /// end.
    DisappearingRequest in Disappearing {
        Set,
        Get,
    }
}
