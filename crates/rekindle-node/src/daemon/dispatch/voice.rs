//! Our own voice session (until E4.1 brings the daemon's voice engine): the
//! session a join establishes is the Host's own record (`host::own_voice`),
//! and every join and leave writes our beat at once
//! (`adapters::presence::voice_changed`, plan E3.4 "Constant rate"), so the
//! members' voice rosters list us from it. No beat carries our mute and
//! deafen.

use std::future::{ready, Future};

use rekindle_ipc::protocol::voice::{Join, Leave, SetDeafened, SetMuted, Status};
use rekindle_ipc::protocol::{Answer, Handle, IpcResponse, Refusal, VoiceRequest};
use rekindle_transport::operations::voice::{join_voice, VoiceSession};

use super::DaemonContext;
use crate::daemon::dispatch::StateServes;
use crate::daemon::DaemonState;
use crate::host::adapters::presence::voice_changed;

/// Route one voice request: the router's one arm for the domain.
pub(crate) async fn route(
    ctx: &DaemonContext,
    state: DaemonState,
    request: VoiceRequest,
) -> IpcResponse {
    match state.serves(request.lane()) {
        Ok(()) => request.route(&Voice { ctx }).await,
        Err(refused) => refused.into(),
    }
}

/// What answers every request about our own voice session.
struct Voice<'a> {
    ctx: &'a DaemonContext,
}

fn in_no_channel() -> Refusal {
    Refusal::new(409, "not in a voice channel")
}

impl Voice<'_> {
    /// The session is ours to tell only where this Host runs our voice: the
    /// desktop keeps its own until E4.1 (`ShellHooks::session_presence`), and
    /// "in no channel" from here would be false there.
    fn runs_our_voice(&self) -> Result<(), Refusal> {
        match self.ctx.shell {
            None => Ok(()),
            Some(_) => Err(Refusal::new(501, "the desktop runs this identity's voice")),
        }
    }

    fn join(&self, request: &Join) -> Answer<Join> {
        let transport = self.ctx.require_transport()?;
        let membership = self.ctx.resolve_community(&request.community)?;
        let session = join_voice(
            &transport,
            &membership,
            &request.channel,
            request.muted,
            request.deafened,
        )
        .map_err(|e| Refusal::new(500, format!("voice join failed: {e}")))?;
        // One channel at a time: a session in another community ends, and
        // our beat there stops naming its channel.
        let (joined, replaced) = self.ctx.own_voice.join(session);
        if let Some(replaced) = replaced.filter(|r| r.community != joined.community) {
            voice_changed(self.ctx, &replaced.community);
        }
        voice_changed(self.ctx, &joined.community);
        Ok(joined)
    }

    /// Answering "left" while in no channel would be a success that did not
    /// happen.
    fn leave(&self) -> Answer<Leave> {
        let left = self.ctx.own_voice.leave().ok_or_else(in_no_channel)?;
        voice_changed(self.ctx, &left.community);
        Ok(left)
    }

    fn status(&self) -> Answer<Status> {
        self.runs_our_voice()?;
        Ok(self.ctx.own_voice.view())
    }

    fn change(&self, change: impl FnOnce(&mut VoiceSession)) -> Answer<SetMuted> {
        self.runs_our_voice()?;
        self.ctx.own_voice.change(change).ok_or_else(in_no_channel)
    }
}

impl Handle<Join> for Voice<'_> {
    fn handle(&self, request: Join) -> impl Future<Output = Answer<Join>> + Send {
        ready(self.join(&request))
    }
}

impl Handle<Leave> for Voice<'_> {
    fn handle(&self, _: Leave) -> impl Future<Output = Answer<Leave>> + Send {
        ready(self.leave())
    }
}

impl Handle<Status> for Voice<'_> {
    fn handle(&self, _: Status) -> impl Future<Output = Answer<Status>> + Send {
        ready(self.status())
    }
}

impl Handle<SetMuted> for Voice<'_> {
    fn handle(&self, request: SetMuted) -> impl Future<Output = Answer<SetMuted>> + Send {
        ready(self.change(|session| session.muted = request.muted))
    }
}

impl Handle<SetDeafened> for Voice<'_> {
    fn handle(&self, request: SetDeafened) -> impl Future<Output = Answer<SetDeafened>> + Send {
        ready(self.change(|session| session.deafened = request.deafened))
    }
}
