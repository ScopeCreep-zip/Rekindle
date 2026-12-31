//! Being in a voice room: joining one, and how we are in it.

use rekindle_ipc::protocol::IpcRequest;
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
            let scope = VoiceScope::Community {
                community: community.into(),
                channel: channel.into(),
            };
            self.join(InVoice {
                scope,
                muted: false,
                deafened: false,
            });
        }
    }

    /// Mute or deafen in the room we are in: the same room, other flags.
    pub(super) fn toggle_voice(&mut self, action: Action) {
        if let Some(mut voice) = self.store.in_voice.clone() {
            if action == Action::Mute {
                voice.muted = !voice.muted;
            } else {
                voice.deafened = !voice.deafened;
            }
            self.join(voice);
        }
    }

    /// Be in a voice room, or in the same one another way.
    fn join(&mut self, voice: InVoice) {
        let VoiceScope::Community { community, channel } = voice.scope.clone() else {
            self.say(Level::Info, asking::CALL_ELSEWHERE);
            return;
        };
        let request = IpcRequest::VoiceJoin {
            community,
            channel,
            muted: voice.muted,
            deafened: voice.deafened,
        };
        self.ask(request, After::Voice(Some(voice)));
    }
}
