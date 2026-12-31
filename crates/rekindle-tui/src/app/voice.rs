//! Being in a voice room: joining one, and how we are in it.

use rekindle_ipc::protocol::{voice, IpcRequest};
use rekindle_types::subscription_events::VoiceScope;
use rekindle_workspace::target::Target;

use super::App;
use crate::input::action::Action;
use crate::jobs::After;
use crate::overlay::toast::Level;
use crate::store::InVoice;
use crate::words::asking;

impl App {
    pub(super) fn join_voice(&mut self) {
        if let Some(Target::Voice { community, channel }) =
            self.focused().map(|pane| pane.target.clone())
        {
            let (community, channel): (String, String) = (community.into(), channel.into());
            let request = voice::Join {
                community: community.clone(),
                channel: channel.clone(),
                muted: false,
                deafened: false,
            };
            let voice = InVoice {
                scope: VoiceScope::Community { community, channel },
                muted: false,
                deafened: false,
            };
            self.ask(IpcRequest::from(request), After::Voice(Some(voice)));
        }
    }

    /// Mute or deafen ourselves in the room we are in.
    pub(super) fn toggle_voice(&mut self, action: Action) {
        let Some(mut voice) = self.store.in_voice.clone() else {
            return;
        };
        if !matches!(voice.scope, VoiceScope::Community { .. }) {
            self.say(Level::Info, asking::CALL_ELSEWHERE);
            return;
        }
        let request = if action == Action::Mute {
            voice.muted = !voice.muted;
            IpcRequest::from(voice::SetMuted { muted: voice.muted })
        } else {
            voice.deafened = !voice.deafened;
            IpcRequest::from(voice::SetDeafened {
                deafened: voice.deafened,
            })
        };
        self.ask(request, After::Voice(Some(voice)));
    }
}
