//! The community activities: scheduled events, their RSVPs and the game servers (plan E3.1), carried as `CommunityRequest::Activities`.

use rekindle_types::event::EventInfo;
use rekindle_types::game_server::GameServerInfo;

use crate::protocol::request::{domain, redacted, request};
use crate::protocol::AgentCapability;

request! {
    /// A community's events, by start time, with their attendees.
    #[derive(Debug)]
    EventList { community: String },
    "EventList", Query, Authenticated, Some(AgentCapability::CommunitiesRead)
        => Vec<EventInfo>
}

request! {
    /// One event's attendees.
    #[derive(Debug)]
    EventAttendees { community: String, event_id: String },
    "EventAttendees", Query, Authenticated, Some(AgentCapability::CommunitiesRead)
        => Vec<rekindle_types::event::EventRsvp>
}

request! {
    /// Schedule an event; answered with its id.
    EventCreate {
        community: String,
        #[serde(with = "rekindle_types::wire_json")]
        event: rekindle_types::event::NewEvent,
    },
    "EventCreate", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => String
}

impl std::fmt::Debug for EventCreate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self { community, event } = self;
        f.debug_struct("EventCreate")
            .field("community", community)
            .field("title_len", &event.title.len())
            .field("description_len", &event.description.len())
            .field("start_time", &event.start_time)
            .finish_non_exhaustive()
    }
}

request! {
    /// Change an event's fields.
    EventEdit {
        community: String,
        event_id: String,
        edit: rekindle_types::event::EventEdit,
    },
    "EventEdit", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

impl std::fmt::Debug for EventEdit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            community,
            event_id,
            edit,
        } = self;
        f.debug_struct("EventEdit")
            .field("community", community)
            .field("event_id", event_id)
            .field("title_len", &edit.title.as_ref().map(String::len))
            .field("start_time", &edit.start_time)
            .finish_non_exhaustive()
    }
}

request! {
    /// Cancel an event (kept, marked cancelled).
    #[derive(Debug)]
    EventCancel { community: String, event_id: String },
    "EventCancel", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// Delete an event.
    #[derive(Debug)]
    EventDelete { community: String, event_id: String },
    "EventDelete", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// Our answer to an event: `going`, `interested` (or `maybe`), `declined`.
    #[derive(Debug)]
    EventRsvp {
        community: String,
        event_id: String,
        status: String,
    },
    "EventRsvp", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// A community's game servers, newest first.
    #[derive(Debug)]
    GameServerList { community: String },
    "GameServerList", Query, Authenticated, Some(AgentCapability::CommunitiesRead)
        => Vec<GameServerInfo>
}

request! {
    /// Add a game server to a community; answered with its id.
    GameServerAdd {
        community: String,
        game_id: String,
        label: String,
        address: String,
    },
    "GameServerAdd", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => String
}

request! {
    /// Remove a community's game server.
    #[derive(Debug)]
    GameServerRemove {
        community: String,
        server_id: String,
    },
    "GameServerRemove", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

// A server's label is a member's own words, its address where it can be found.
redacted!(
    GameServerAdd { community, game_id; label, address },
);

domain! {
    /// A community activities request.
    ActivityRequest in Community::Activities {
        EventList,
        EventAttendees,
        EventCreate,
        EventEdit,
        EventCancel,
        EventDelete,
        EventRsvp,
        GameServerList,
        GameServerAdd,
        GameServerRemove,
    }
}
