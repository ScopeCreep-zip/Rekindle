//! A community's events (plan E3.1 E4) and game servers (H1).

use std::future::{ready, Future};

use rekindle_ipc::protocol::community::activities::{
    EventAttendees, EventCancel, EventCreate, EventDelete, EventEdit, EventList, EventRsvp,
    GameServerAdd, GameServerList, GameServerRemove,
};
use rekindle_ipc::protocol::{Answer, Handle};

use super::Communities;
use crate::daemon::dispatch::runtime_refused;
use crate::host::adapters::governance::game_servers::NewGameServer;

impl Handle<EventList> for Communities<'_> {
    async fn handle(&self, r: EventList) -> Answer<EventList> {
        let community = self.anchor(&r.community)?;
        self.governance()
            .events(&community)
            .await
            .map_err(|e| runtime_refused(&e, "events"))
    }
}

impl Handle<EventAttendees> for Communities<'_> {
    fn handle(&self, r: EventAttendees) -> impl Future<Output = Answer<EventAttendees>> + Send {
        ready(self.anchor(&r.community).and_then(|community| {
            self.governance()
                .event_attendees(&community, &r.event_id)
                .map_err(|e| runtime_refused(&e, "event attendees"))
        }))
    }
}

impl Handle<EventCreate> for Communities<'_> {
    async fn handle(&self, r: EventCreate) -> Answer<EventCreate> {
        let community = self.anchor(&r.community)?;
        self.governance()
            .create_event(&community, r.event)
            .await
            .map_err(|e| runtime_refused(&e, "event create"))
    }
}

impl Handle<EventEdit> for Communities<'_> {
    async fn handle(&self, r: EventEdit) -> Answer<EventEdit> {
        let community = self.anchor(&r.community)?;
        self.governance()
            .edit_event(&community, &r.event_id, r.edit)
            .await
            .map_err(|e| runtime_refused(&e, "event edit"))
    }
}

impl Handle<EventCancel> for Communities<'_> {
    async fn handle(&self, r: EventCancel) -> Answer<EventCancel> {
        let community = self.anchor(&r.community)?;
        self.governance()
            .cancel_event(&community, &r.event_id)
            .await
            .map_err(|e| runtime_refused(&e, "event cancel"))
    }
}

impl Handle<EventDelete> for Communities<'_> {
    async fn handle(&self, r: EventDelete) -> Answer<EventDelete> {
        let community = self.anchor(&r.community)?;
        self.governance()
            .delete_event(&community, &r.event_id)
            .await
            .map_err(|e| runtime_refused(&e, "event delete"))
    }
}

impl Handle<EventRsvp> for Communities<'_> {
    async fn handle(&self, r: EventRsvp) -> Answer<EventRsvp> {
        let community = self.anchor(&r.community)?;
        self.governance()
            .set_event_rsvp(&community, &r.event_id, &r.status)
            .await
            .map_err(|e| runtime_refused(&e, "event RSVP"))
    }
}

impl Handle<GameServerList> for Communities<'_> {
    async fn handle(&self, r: GameServerList) -> Answer<GameServerList> {
        let community = self.anchor(&r.community)?;
        self.governance()
            .game_servers(&community)
            .await
            .map_err(|e| runtime_refused(&e, "game servers"))
    }
}

impl Handle<GameServerAdd> for Communities<'_> {
    async fn handle(&self, r: GameServerAdd) -> Answer<GameServerAdd> {
        let community = self.anchor(&r.community)?;
        let server = NewGameServer {
            game_id: r.game_id,
            label: r.label,
            address: r.address,
        };
        self.governance()
            .add_game_server(&community, server)
            .await
            .map_err(|e| runtime_refused(&e, "game server add"))
    }
}

impl Handle<GameServerRemove> for Communities<'_> {
    async fn handle(&self, r: GameServerRemove) -> Answer<GameServerRemove> {
        let community = self.anchor(&r.community)?;
        self.governance()
            .remove_game_server(&community, &r.server_id)
            .await
            .map_err(|e| runtime_refused(&e, "game server remove"))
    }
}
