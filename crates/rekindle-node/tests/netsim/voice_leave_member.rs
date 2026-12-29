//! A voice session's deps for the netsim: a member in one community voice
//! channel whose community sends are a real Host's gossip, so the netsim
//! drives the production leave (`rekindle_voice::session::announce_leave`,
//! `leave_voice`) over simulated Veilid. The channel's roster is empty: the
//! observer is a member not on the call, whom the leave's mesh copy is for.
//! Nothing else of a voice session runs here.

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use async_trait::async_trait;
use parking_lot::Mutex;
use rekindle_codec::community::envelope::CommunityEnvelope;
use rekindle_lifecycle::SessionScope;
use rekindle_node::host::adapters::governance::HostGovernance;
use rekindle_secrets::media_sender_key::keyring::{ChannelSenderKeyStore, ChannelSenderKeys};
use rekindle_voice::session_deps::{
    AudioPrefs, CallMediaKeys, MediaKeySource, VoiceIdentity, VoiceLoopScopes, VoicePeer,
    VoiceSessionDeps, VoiceSessionEvent, VoiceSessionStartup, VoiceShutdownOpts,
};
use rekindle_voice::transport::{VoicePacket, VoiceTransport};
use rekindle_voice::VoiceError;

/// One member's voice session in `channel` of `community`.
pub struct LeavingMember {
    gov: HostGovernance,
    community: String,
    channel: String,
    transport: Arc<tokio::sync::Mutex<VoiceTransport>>,
    keys: ChannelSenderKeyStore,
    /// What the session did, in order.
    pub steps: Mutex<Vec<&'static str>>,
}

impl LeavingMember {
    pub fn new(gov: HostGovernance, community: &str, channel: &str) -> Arc<Self> {
        Arc::new(Self {
            gov,
            community: community.into(),
            channel: channel.into(),
            transport: Arc::new(tokio::sync::Mutex::new(VoiceTransport::new(channel.into()))),
            keys: ChannelSenderKeyStore::default(),
            steps: Mutex::default(),
        })
    }
}

impl MediaKeySource for LeavingMember {
    fn channel_sender_keys(&self, community_id: &str, channel_id: &str) -> Arc<ChannelSenderKeys> {
        self.keys.keys(community_id, channel_id)
    }
    fn call_media(&self, _: &str) -> Option<CallMediaKeys> {
        None
    }
}

#[async_trait]
impl VoiceSessionDeps for LeavingMember {
    fn active_channel_info(&self) -> (String, Option<String>) {
        (self.channel.clone(), Some(self.community.clone()))
    }
    fn current_shared_transport(&self) -> Option<Arc<tokio::sync::Mutex<VoiceTransport>>> {
        Some(Arc::clone(&self.transport))
    }
    fn send_community_envelope(&self, community_id: &str, envelope: &CommunityEnvelope) {
        self.gov.send_to_mesh_impl(community_id, envelope);
    }
    fn send_community_envelope_while(
        &self,
        community_id: &str,
        envelope: &CommunityEnvelope,
        still: rekindle_types::still_wanted::StillWanted,
    ) {
        self.gov.send_to_mesh_while(community_id, envelope, still);
    }
    async fn send_channel_envelope_now(&self, _: &str, _: &str, _: &CommunityEnvelope) -> usize {
        // The roster is empty: nobody else is on the call.
        0
    }
    async fn send_community_envelope_now(
        &self,
        community_id: &str,
        envelope: &CommunityEnvelope,
    ) -> usize {
        // An error is a leave that could not be signed or encoded: the test
        // fails on it. A hung route is not an error; the leave's bound cuts it.
        (self.gov.send_to_mesh_awaited(community_id, envelope).await)
            .expect("the leave's mesh copy is signed and encoded")
    }
    async fn end_channel_session(&self, _: &str, _: &str) {
        self.steps.lock().push("session ended");
    }
    fn log_voice_membership(&self, _: &str, _: &str, _: bool) {}
    fn owner_key(&self) -> Result<String, VoiceError> {
        Ok("owner".into())
    }
    fn emit_voice_event(&self, event: VoiceSessionEvent) {
        if matches!(event, VoiceSessionEvent::UserLeft { .. }) {
            self.steps.lock().push("user left");
        }
    }
    fn take_loop_scopes(&self, _: VoiceShutdownOpts) -> VoiceLoopScopes {
        VoiceLoopScopes {
            loops: None,
            monitor: None,
            mcu: None,
            egress: None,
        }
    }
    fn stop_devices_and_clear_engine(&self) {
        self.steps.lock().push("devices stopped");
    }
    fn clear_voice_channels(&self) {}

    fn sign_media_session_key(&self, _: &str, _: &str, _: &[u8]) -> Option<Vec<u8>> {
        unreachable!("not on the leave path")
    }
    fn clock(&self) -> Arc<dyn rekindle_utils::Clock> {
        unreachable!("not on the leave path")
    }
    fn voice_self_identity(&self, _: Option<&str>) -> String {
        unreachable!("not on the leave path")
    }
    fn identity_secret(&self) -> Result<[u8; 32], VoiceError> {
        unreachable!("not on the leave path")
    }
    fn voice_engine_present(&self) -> bool {
        unreachable!("not on the leave path")
    }
    fn set_voice_engine_muted(&self, _: bool) {
        unreachable!("not on the leave path")
    }
    fn set_voice_engine_deafened(&self, _: bool) {
        unreachable!("not on the leave path")
    }
    fn pre_stage_voice_channel(&self) {
        unreachable!("not on the leave path")
    }
    fn voice_peers(&self, _: &str, _: &str) -> Vec<VoicePeer> {
        unreachable!("not on the leave path")
    }
    fn channel_is_stage(&self, _: &str, _: &str) -> bool {
        unreachable!("not on the leave path")
    }
    fn request_media_key(&self, _: &str, _: &str, _: &str, _: u64) {
        unreachable!("not on the leave path")
    }
    fn send_receiver_report(&self, _: &str, _: Vec<u8>) {
        unreachable!("not on the leave path")
    }
    fn we_are_stage_speaker(&self, _: &str, _: &str, _: &str) -> bool {
        unreachable!("not on the leave path")
    }
    fn sender_is_stage_speaker(&self, _: &str, _: &str, _: &str) -> bool {
        unreachable!("not on the leave path")
    }
    fn record_packet_drop(&self) {
        unreachable!("not on the leave path")
    }
    fn packet_drops(&self) -> u64 {
        unreachable!("not on the leave path")
    }
    fn scope(&self) -> Arc<SessionScope> {
        unreachable!("not on the leave path")
    }
    fn current_identity(&self) -> Result<VoiceIdentity, VoiceError> {
        unreachable!("not on the leave path")
    }
    fn check_not_in_call(&self, _: &str) -> Result<(), VoiceError> {
        unreachable!("not on the leave path")
    }
    fn audio_prefs(&self) -> AudioPrefs {
        unreachable!("not on the leave path")
    }
    fn init_voice_session(
        &self,
        _: &AudioPrefs,
        _: &str,
        _: Option<&str>,
        _: Option<&[u8]>,
    ) -> Result<VoiceSessionStartup, VoiceError> {
        unreachable!("not on the leave path")
    }
    async fn resolve_peer_route(&self, _: &str) -> Option<Vec<u8>> {
        unreachable!("not on the leave path")
    }
    fn broadcast_media_capabilities(&self, _: &str, _: &str) {
        unreachable!("not on the leave path")
    }
    fn emit_local_joined(
        &self,
        _: &rekindle_voice::session_state::VoiceSessionState,
        _: &str,
        _: Option<&str>,
        _: &str,
        _: &str,
    ) {
        unreachable!("not on the leave path")
    }
    fn spawn_voice_loops(
        &self,
        _: &str,
        _: Arc<tokio::sync::Mutex<VoiceTransport>>,
        _: Arc<AtomicBool>,
        _: Arc<AtomicBool>,
    ) -> Result<(), VoiceError> {
        unreachable!("not on the leave path")
    }
    fn restart_audio_devices(&self) -> Result<(), VoiceError> {
        unreachable!("not on the leave path")
    }
    fn current_voice_flags(&self) -> Result<(Arc<AtomicBool>, Arc<AtomicBool>), VoiceError> {
        unreachable!("not on the leave path")
    }
    fn active_community_id(&self) -> Option<String> {
        unreachable!("not on the leave path")
    }
    fn our_media_route_blob(&self) -> Option<Vec<u8>> {
        unreachable!("not on the leave path")
    }
    fn my_display_name(&self) -> Option<String> {
        unreachable!("not on the leave path")
    }
    fn pre_stage_mcu_channel(&self) -> tokio::sync::mpsc::Receiver<VoicePacket> {
        unreachable!("not on the leave path")
    }
    fn begin_mcu_scope(&self) -> Option<Arc<SessionScope>> {
        unreachable!("not on the leave path")
    }
    async fn stop_active_mcu(&self) {
        unreachable!("not on the leave path")
    }
    fn stop_audio_devices(&self) {
        unreachable!("not on the leave path")
    }
    fn set_voice_engine_devices(&self, _: Option<String>, _: Option<String>) {
        unreachable!("not on the leave path")
    }
    fn voice_engine_device_config(&self) -> (Option<String>, Option<String>) {
        unreachable!("not on the leave path")
    }
    fn set_voice_engine_input_channels(&self, _: BTreeMap<String, Vec<u16>>) {
        unreachable!("not on the leave path")
    }
    fn emit_device_changed(&self, _: String, _: String, _: String) {
        unreachable!("not on the leave path")
    }
    fn emit_system_alert(&self, _: String, _: String) {
        unreachable!("not on the leave path")
    }
    async fn resolve_member_display_name(&self, _: &str, _: &str) -> Option<String> {
        unreachable!("not on the leave path")
    }
}
