//! The host's side of [`rekindle_ipc::HostApi`] (plan E1.1): the trait,
//! [`Caller`] and [`ConnId`] live in `rekindle-ipc`, so frontends name them
//! without the node.

use rekindle_events::EventStream;
use rekindle_ipc::error::IpcError;
use rekindle_ipc::protocol::{IpcRequest, IpcResponse};
use rekindle_ipc::{Caller, HostApi};
use rekindle_types::dto::{skin_library::SkinServed, CommandError};
use rekindle_types::subscription_events::{Cursor, SubscriptionEvent};

use super::gate::IntentOwner;

impl super::Host {
    /// Open the desktop stream with final window delivery accounting.
    #[must_use]
    pub fn desktop_events(&self) -> rekindle_events::journal::PresentingStream {
        self.ctx.journal.subscribe_presenting()
    }

    /// Open the simulator's direct frontend, which accepts every event.
    #[cfg(feature = "netsim-entry")]
    #[must_use]
    pub fn simulated_frontend_events(&self) -> rekindle_events::EventStream {
        self.ctx.journal.subscribe_frontend()
    }

    /// Where the unlocked identity's own-records stage is (plan E2.5 FC3),
    /// for a window's first read; changes follow as
    /// `NetworkEvent::OwnRecordsChanged`.
    #[must_use]
    pub fn own_records_stage(&self) -> rekindle_transport::operations::friend::OwnRecordsStage {
        self.ctx.friend_stores.own_records.get()
    }

    /// Journal `event` as one of the session's standing events (plan E7.1:
    /// a security alert the shell raises at login): every window that opens
    /// later is handed it ([`Self::standing`]).
    pub fn publish_standing(
        &self,
        event: rekindle_types::subscription_events::SubscriptionEvent,
    ) -> Cursor {
        self.ctx.journal.publish_standing(event)
    }

    /// Journal `event` as the current value of the session state `key`
    /// (plan C7.29: the voice roster): a window that opens later is handed
    /// the latest value, then the live changes.
    pub fn publish_state(
        &self,
        key: &str,
        event: rekindle_types::subscription_events::SubscriptionEvent,
    ) -> Cursor {
        self.ctx.journal.publish_state(key, event)
    }

    /// We joined or left a voice channel in `community_id` (plan E3.4
    /// S8-pre): the shell calls this when its voice session starts or ends,
    /// until E4.1 makes voice the Host's.
    pub fn voice_presence_changed(&self, community_id: &str) {
        super::adapters::presence::voice_changed(&self.ctx, community_id);
    }

    /// Our session in `community_id` as the Host holds it (plan E3.4
    /// S8-pre ruling): status and game from our own presence, the channel
    /// we are in from the community. The shell's registry row reads it
    /// until S8a removes the row.
    #[must_use]
    pub fn own_community_session(
        &self,
        community_id: &str,
    ) -> rekindle_types::presence::MemberSession {
        super::adapters::presence::own_session(&self.ctx, community_id)
    }

    /// Our sharing consent in `community_id` (`set_presence_policy`),
    /// default-deny in a community we do not hold.
    #[must_use]
    pub fn presence_policy(
        &self,
        community_id: &str,
    ) -> rekindle_types::presence::PresenceSharingPolicy {
        super::adapters::presence::presence_policy(&self.ctx, community_id)
    }

    /// Mute `peer`'s calls for `duration_ms` (`mute_caller_temp`).
    pub async fn mute_caller_temp(&self, peer: String, duration_ms: u64) {
        super::adapters::calls::mute_caller_temp(&self.ctx, peer, duration_ms).await;
    }

    /// Whether `peer`'s calls are muted now.
    #[must_use]
    pub fn caller_temp_muted(&self, peer: &str) -> bool {
        self.ctx.call_mutes.is_muted(peer, self.ctx.clock.now_ms())
    }

    /// The session state `key` ended: no later window is handed it.
    pub fn clear_state(&self, key: &str) {
        self.ctx.journal.clear_state(key);
    }

    /// The window showing `community` closed: the withdrawal of its join,
    /// if the session holds one, is not handed to any later window
    /// ([`super::join_withdrawal`]).
    pub fn join_withdrawal_dismissed(&self, community: &str) {
        super::join_withdrawal::dismiss(&self.ctx, community);
    }

    /// The communities whose withdrawn join the session still holds (a
    /// community window shows it in place until it closes).
    #[must_use]
    pub fn withdrawn_communities(&self) -> Vec<String> {
        super::join_withdrawal::held(&self.ctx)
    }

    /// The session's standing events with their cursors: the snapshot a GUI
    /// window that just opened is handed before its live events.
    #[must_use]
    pub fn standing(&self) -> Vec<rekindle_types::subscription_events::Sequenced> {
        self.ctx.journal.standing()
    }

    /// The complete set of reviews the backend holds for the unlocked
    /// identity (plan E3.2 S7d-keys.10): unexpired, neither committed,
    /// cancelled nor replaced, each under its publication id; empty while
    /// locked. A window is handed it with the standing events on every
    /// subscribe and resume, so a review raised before it subscribed (the
    /// unlock barrier's `ReEnrolDevice`) still reaches it.
    #[must_use]
    pub fn held_reviews(&self) -> SubscriptionEvent {
        SubscriptionEvent::HeldReviews(super::held_reviews_of(&self.ctx))
    }

    /// Recheck a queued backend review just before delivering it to the shell.
    #[must_use]
    pub fn holds_review(
        &self,
        hold_id: rekindle_types::intent::IntentId,
        intent_id: rekindle_types::intent::IntentId,
    ) -> bool {
        self.ctx.require_owner().is_ok_and(|identity| {
            let owner = IntentOwner {
                conn: None,
                identity,
            };
            self.ctx
                .intents
                .holds_review(hold_id, intent_id, &owner, self.ctx.clock.now_ms())
        })
    }

    /// Stage a prekey cutover at the point immediately before the
    /// identity transaction, for the simulated crash/restart scenario.
    ///
    /// # Panics
    /// The simulated Host must be unlocked and its test vault writable.
    #[cfg(feature = "netsim-entry")]
    pub fn netsim_stage_prekey_cutover(&self) {
        let guard = self.ctx.vault.lock();
        let vault = guard.as_ref().expect("the simulated identity is unlocked");
        rekindle_vault::typed::owner_keys::stage_prekey_owner(
            vault,
            &rekindle_vault::typed::owner_keys::OwnerEntry {
                record_key: "simulated-provisional-record".to_owned(),
                keypair: zeroize::Zeroizing::new("simulated-provisional-owner".to_owned()),
            },
        )
        .expect("stage the replacement owner");
    }

    /// The committed prekey record and whether a staged owner remains.
    ///
    /// # Panics
    /// The simulated Host has no unlocked prekey owner or its test vault is unreadable.
    #[cfg(feature = "netsim-entry")]
    pub fn netsim_prekey_cutover_state(&self) -> (String, bool) {
        use rekindle_vault::{
            typed::owner_keys::{load_owner, OwnerKey},
            VaultKey,
        };
        let guard = self.ctx.vault.lock();
        let vault = guard.as_ref().expect("the simulated identity is unlocked");
        let owner = load_owner(vault, OwnerKey::Prekeys)
            .unwrap()
            .expect("prekey owner saved");
        (
            owner.record_key,
            vault.get(&VaultKey::PendingPrekeyOwner).unwrap().is_some(),
        )
    }

    /// A fresh `SystemAlert` id, for an alert the shell raises through
    /// the Host ([`Self::publish_standing`]).
    #[must_use]
    pub fn alert_id(&self) -> String {
        self.ctx.alert_id()
    }
}

#[async_trait::async_trait]
impl HostApi for super::Host {
    async fn call(&self, caller: Caller, req: IpcRequest) -> IpcResponse {
        self.ctx.call(req, &caller).await
    }

    async fn skin_file(&self, path: &str) -> Result<SkinServed, CommandError> {
        // SkinFile is an open query. The same file handler validates
        // the path and checks package access for shell and bus callers.
        super::skin::serve::file(&self.ctx, path)
            .await
            .map_err(|error| match error {
                IpcResponse::Error {
                    code,
                    message,
                    remediation,
                } => CommandError::Failed {
                    code,
                    message,
                    remediation,
                },
                _ => CommandError::internal("Unexpected skin file response"),
            })
    }

    async fn subscribe(&self, from: Option<Cursor>) -> Result<EventStream, IpcError> {
        Ok(self.ctx.journal.subscribe(from))
    }
}
