//! Key rotation — ROTATE_INIT / ROTATE_COMMIT.
//!
//! [`KeyRotation`] is a session's rotation state, owned by the Control
//! lane: the key generations (`session::rotation`), and, while a rotation
//! this side initiated is in progress, its deadline and the caller awaiting
//! it.
//!
//! A rotation frame is handled in two steps. Its handler (`on_init`,
//! `on_commit`) runs with every other frame's, synchronously, and stages
//! the next epoch's keys. [`KeyRotation::settle`] then installs them, after
//! the handler's own frames are sealed:
//!
//! 1. the audit chains' owner is told of the rotation and, in that same
//!    step, puts the encoder under the next epoch
//!    (`ChainInput::Rekey`): no packet of the next epoch exists, in
//!    either direction, before its chain knows of the rotation. A
//!    responder's ROTATE_COMMIT is sealed before this, under the keys its
//!    initiator still holds;
//! 2. the Control lane waits for that;
//! 3. the read task, which has read nothing since the rotation frame
//!    (`io::epoch_gate`), takes the inbound keys and reads on.
//!
//! When both ends initiate at once, one rotation happens: the dialler's.

use std::time::Duration;

use tokio::sync::{mpsc, oneshot};

use crate::v4::audit::chain::Rekey;
use crate::v4::clock::Instant;
use crate::v4::codec::aead::AeadAlgorithm;
use crate::v4::codec::channel::rotate as codec;
use crate::v4::crypto::keys::EpochSecret;
use crate::v4::handlers::HandlerError;
use crate::v4::io::control_loop::audit_merge::ChainInput;
use crate::v4::io::control_loop::shared_state::SessionStateHandle;
use crate::v4::io::encode::EpochKeys;
use crate::v4::io::epoch_gate::{EpochInstall, EpochInstaller};
use crate::v4::session::rotation::{Generation, RotationCoordinator, RotationError};
use crate::v4::session::state::SessionState;
use crate::v4::session::SessionRole;
use crate::v4::wire::frame_kind::ChannelKind;
use crate::v4::wire::outbound::{OutboundFrame, Payload};

/// Resolves the caller of a rotation this side initiated.
pub type RotationDone = oneshot::Sender<Result<(), RotationError>>;

/// A session's key rotation state.
pub struct KeyRotation {
    coordinator: RotationCoordinator,
    role: SessionRole,
    algorithm: AeadAlgorithm,
    /// The key epoch in force, as the envelope's epoch flag carries it.
    epoch: u8,
    session: SessionStateHandle,
    chains: mpsc::Sender<ChainInput>,
    installer: EpochInstaller,
    /// How long the peer has to answer this side's ROTATE_INIT with its
    /// ROTATE_COMMIT (`Deadlines::rotation_commit`); the session ends at
    /// the deadline.
    commit_deadline: Duration,
    /// A rotation this side initiated, awaiting the peer's COMMIT.
    initiated: Option<Initiated>,
    /// The next epoch, staged by a rotation frame's handler for `settle`.
    staged: Option<Staged>,
}

struct Initiated {
    /// When the peer's COMMIT is due.
    deadline: Instant,
    /// The caller awaiting the rotation; none for one the transport
    /// started itself.
    done: Option<RotationDone>,
}

struct Staged {
    encoder: EpochKeys,
    decoder: EpochKeys,
    outbound: Rekey,
    inbound: Rekey,
    /// The caller of the rotation this one completes.
    done: Option<RotationDone>,
}

/// The session ended while a rotation was being installed.
#[derive(Debug)]
pub struct Unsettled;

impl KeyRotation {
    #[must_use]
    pub fn new(
        secret: EpochSecret,
        role: SessionRole,
        algorithm: AeadAlgorithm,
        session: SessionStateHandle,
        chains: mpsc::Sender<ChainInput>,
        installer: EpochInstaller,
        commit_deadline: Duration,
    ) -> Self {
        Self {
            coordinator: RotationCoordinator::new(secret),
            role,
            algorithm,
            epoch: 0,
            session,
            chains,
            installer,
            commit_deadline,
            initiated: None,
            staged: None,
        }
    }

    /// Begin a rotation at `now`; `done`, if any, resolves when it ends.
    /// On success the returned ROTATE_INIT is the caller's to send, and
    /// the peer's COMMIT is due the commit deadline after `now`. A rotation
    /// that does not start resolves `done` with why and changes nothing.
    pub(crate) fn initiate(&mut self, now: Instant, done: Option<RotationDone>) -> Option<OutboundFrame> {
        match self.begin() {
            Ok(init) => {
                self.initiated = Some(Initiated { deadline: now + self.commit_deadline, done });
                Some(init)
            }
            Err(error) => {
                tracing::debug!(%error, "rotation not started");
                if let Some(done) = done {
                    let _ = done.send(Err(error));
                }
                None
            }
        }
    }

    fn begin(&mut self) -> Result<OutboundFrame, RotationError> {
        if self.session.read().session_state != SessionState::Established {
            return Err(RotationError::SessionNotEstablished);
        }
        let init = self.coordinator.initiate()?;
        tracing::info!(rotation_id = %init.rotation_id, generation = init.generation, "rotation initiated");
        Ok(share_frame(ChannelKind::RotateInit, &init))
    }

    /// The key epoch in force: it changes at each rotation installed
    /// ([`Self::settle`]).
    pub(crate) fn epoch(&self) -> u8 {
        self.epoch
    }

    /// When the peer's COMMIT to the rotation this side initiated is due;
    /// `None` with none awaiting one.
    pub(crate) fn commit_due(&self) -> Option<Instant> {
        self.initiated.as_ref().map(|initiated| initiated.deadline)
    }

    /// Whether the peer's COMMIT to our ROTATE_INIT is overdue at `now`.
    /// An overdue rotation resolves its caller with `CommitTimeout`; the
    /// session is the caller's to end.
    pub(crate) fn timed_out(&mut self, now: Instant) -> bool {
        match self.initiated.take_if(|initiated| now >= initiated.deadline) {
            Some(overdue) => {
                if let Some(done) = overdue.done {
                    let _ = done.send(Err(RotationError::CommitTimeout));
                }
                true
            }
            None => false,
        }
    }

    /// Responder: take the peer's ROTATE_INIT, answer ROTATE_COMMIT and
    /// stage the next epoch.
    ///
    /// When both ends initiated, the dialler passes the listener's
    /// ROTATE_INIT over; the listener withdraws its own rotation and answers
    /// the dialler's, which completes its caller's too.
    ///
    /// # Errors
    ///
    /// `Codec` for a malformed payload (the frame is refused);
    /// session-fatal when the rotation or its keys fail.
    pub fn on_init(&mut self, outbound: &mut Vec<OutboundFrame>, payload: &[u8]) -> Result<(), HandlerError> {
        let init = codec::decode(payload)?;

        let superseded = match (self.initiated.take(), self.role) {
            (Some(ours), SessionRole::Dialler) => {
                tracing::info!(rotation_id = %init.rotation_id, "simultaneous rotation: ours stands, the peer's ROTATE_INIT is passed over");
                self.initiated = Some(ours);
                return Ok(());
            }
            (Some(ours), SessionRole::Listener) => {
                tracing::info!(rotation_id = %init.rotation_id, "simultaneous rotation: ours withdrawn for the peer's");
                self.coordinator.withdraw();
                ours.done
            }
            (None, _) => None,
        };

        let (commit, generation) = self.coordinator.respond(&init).map_err(HandlerError::Rotation)?;
        self.stage(&generation, superseded)?;
        outbound.push(share_frame(ChannelKind::RotateCommit, &commit));
        Ok(())
    }

    /// Initiator: take the peer's ROTATE_COMMIT and stage the next epoch.
    ///
    /// # Errors
    ///
    /// `Codec` for a malformed payload (the frame is refused);
    /// session-fatal for a COMMIT matching no rotation of ours, or when
    /// the rotation or its keys fail.
    pub fn on_commit(&mut self, payload: &[u8]) -> Result<(), HandlerError> {
        let commit = codec::decode(payload)?;
        let generation = self.coordinator.complete(&commit).map_err(HandlerError::Rotation)?;
        let done = self.initiated.take().and_then(|ours| ours.done);
        self.stage(&generation, done)
    }

    fn stage(&mut self, generation: &Generation, done: Option<RotationDone>) -> Result<(), HandlerError> {
        let (outbound, inbound) = (generation.keys.outbound(self.role), generation.keys.inbound(self.role));
        self.staged = Some(Staged {
            encoder: EpochKeys::new(self.algorithm, &outbound).map_err(HandlerError::KeyDerivation)?,
            decoder: EpochKeys::new(self.algorithm, &inbound).map_err(HandlerError::KeyDerivation)?,
            outbound: generation.rekey(&outbound),
            inbound: generation.rekey(&inbound),
            done,
        });
        Ok(())
    }

    /// Finish the rotation frame just handled, once its handler's frames
    /// are sealed: install the epoch it staged, if any, and answer the
    /// read task, which waits for every rotation frame.
    ///
    /// # Errors
    ///
    /// `Unsettled` when the audit chains have ended: the session is over.
    pub async fn settle(&mut self) -> Result<(), Unsettled> {
        let Some(staged) = self.staged.take() else {
            self.installer.answer(None);
            return Ok(());
        };
        let (installed, epoch) = oneshot::channel();
        let rekey = ChainInput::Rekey { outbound: staged.outbound, inbound: staged.inbound, encoder: staged.encoder, installed };
        self.chains.send(rekey).await.map_err(|_| Unsettled)?;
        self.epoch = epoch.await.map_err(|_| Unsettled)?;
        self.installer.answer(Some(EpochInstall { epoch: self.epoch, keys: staged.decoder }));
        tracing::info!(epoch = self.epoch, generation = self.coordinator.generation(), "rotation complete");
        if let Some(done) = staged.done {
            let _ = done.send(Ok(()));
        }
        Ok(())
    }
}

fn share_frame(kind: ChannelKind, share: &codec::RotationShare) -> OutboundFrame {
    OutboundFrame::Channel { kind, payload: Payload::write(|buf| codec::encode(share, buf)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v4::crypto::keys::DerivedKeys;
    use crate::v4::dispatch::test_helpers::{make_test_control_state, make_test_shared_state, ControlEnds};
    use crate::v4::io::decode::FrameDecoder;
    use crate::v4::io::encode::FrameEncoder;
    use crate::v4::io::epoch_gate::Answer;
    use crate::v4::wire::constants::ENVELOPE_LEN;
    use crate::v4::wire::frame_kind::DatagramKind;

    const SECRET: [u8; 32] = [7; 32];

    /// One end of a session: its rotation state, its encoder, and what a
    /// test holds of the rest.
    struct End {
        rotation: KeyRotation,
        encoder: FrameEncoder,
        decoder: FrameDecoder,
        session: SessionStateHandle,
        ends: ControlEnds,
    }

    fn end(role: SessionRole) -> End {
        let session = make_test_shared_state();
        let (state, ends) = make_test_control_state(&session, role, SECRET);
        let keys = DerivedKeys::derive(&EpochSecret::new(SECRET));
        let epoch = |direction| EpochKeys::new(AeadAlgorithm::Aes256Gcm, &direction).unwrap();
        End {
            rotation: state.rotation,
            encoder: FrameEncoder::new(epoch(keys.outbound(role))),
            decoder: FrameDecoder::new(epoch(keys.inbound(role))),
            session,
            ends,
        }
    }

    impl End {
        /// Settle the rotation frame just handled and take what the read
        /// task and the audit chains were given.
        async fn settle(&mut self) -> bool {
            // The chains' owner, which installs the encoder's keys.
            let (chains, encoder) = (&mut self.ends.chains, &self.encoder);
            let owner = async {
                while let Some(input) = chains.recv().await {
                    if let ChainInput::Rekey { encoder: keys, installed, .. } = input {
                        let _ = installed.send(encoder.install_next_epoch(keys));
                    }
                }
            };
            tokio::select! {
                settled = self.rotation.settle() => settled.unwrap(),
                () = owner => panic!("the chains' sender is the rotation, which is alive"),
            }
            // The answer is given before the settle returns.
            match self.ends.epoch_gate.take() {
                Answer::Given(Some(install)) => {
                    self.decoder.install_epoch_keys(install.epoch, install.keys);
                    true
                }
                Answer::Given(None) => false,
                Answer::Pending | Answer::Closed => panic!("the read task is answered for every rotation frame"),
            }
        }

        /// The key epoch of a packet this end seals now, as `peer` opens it.
        fn epoch_as_opened_by(&self, peer: &mut End) -> u8 {
            let packet = self.encoder.encode(OutboundFrame::Datagram { kind: DatagramKind::Notify, payload: Payload::copy_of(b"x") });
            let (envelope, body) = packet.wire_bytes().split_first_chunk::<ENVELOPE_LEN>().unwrap();
            peer.decoder.decode_packet(envelope, body.to_vec()).expect("the peer holds this epoch's keys").envelope.key_epoch()
        }
    }

    fn share_of(frame: OutboundFrame) -> Vec<u8> {
        match frame {
            OutboundFrame::Channel { payload, .. } => payload.to_vec(),
            other => panic!("not a rotation frame: {other:?}"),
        }
    }

    /// When the tests' rotations are initiated.
    const STARTED: Instant = Instant::from_nanos(1_000);

    fn waiter() -> (RotationDone, oneshot::Receiver<Result<(), RotationError>>) {
        oneshot::channel()
    }

    #[tokio::test]
    async fn a_rotation_puts_both_ends_under_the_next_epoch_in_both_directions() {
        let (mut dialler, mut listener) = (end(SessionRole::Dialler), end(SessionRole::Listener));
        let (done, rotated) = waiter();
        let init = dialler.rotation.initiate(STARTED,Some(done)).expect("a rotation starts");

        let mut answer = Vec::new();
        listener.rotation.on_init(&mut answer, &share_of(init)).unwrap();
        let commit = answer.pop().expect("the listener commits");
        // The commit is sealed before the listener's epoch changes.
        assert_eq!(listener.encoder.encode(commit_copy(&commit)).link.key_epoch, 0);
        assert!(listener.settle().await);

        dialler.rotation.on_commit(&share_of(commit)).unwrap();
        assert!(dialler.settle().await);
        assert!(matches!(rotated.await, Ok(Ok(()))));

        assert_eq!(dialler.epoch_as_opened_by(&mut listener), 1);
        assert_eq!(listener.epoch_as_opened_by(&mut dialler), 1);
    }

    /// A second frame carrying `frame`'s share, to seal without consuming it.
    fn commit_copy(frame: &OutboundFrame) -> OutboundFrame {
        match frame {
            OutboundFrame::Channel { kind, payload } => {
                OutboundFrame::Channel { kind: *kind, payload: Payload::copy_of(payload) }
            }
            other => panic!("not a rotation frame: {other:?}"),
        }
    }

    #[tokio::test]
    async fn when_both_ends_initiate_the_diallers_rotation_is_the_one_that_happens() {
        let (mut dialler, mut listener) = (end(SessionRole::Dialler), end(SessionRole::Listener));
        let ((dialler_done, dialler_rotated), (listener_done, listener_rotated)) = (waiter(), waiter());
        let dialler_init = dialler.rotation.initiate(STARTED,Some(dialler_done)).unwrap();
        let listener_init = listener.rotation.initiate(STARTED,Some(listener_done)).unwrap();

        // The dialler passes the listener's INIT over: nothing changes.
        let mut answer = Vec::new();
        dialler.rotation.on_init(&mut answer, &share_of(listener_init)).unwrap();
        assert!(answer.is_empty());
        assert!(!dialler.settle().await);

        // The listener abandons its own and answers the dialler's.
        listener.rotation.on_init(&mut answer, &share_of(dialler_init)).unwrap();
        assert!(listener.settle().await);
        assert!(matches!(listener_rotated.await, Ok(Ok(()))));

        dialler.rotation.on_commit(&share_of(answer.pop().unwrap())).unwrap();
        assert!(dialler.settle().await);
        assert!(matches!(dialler_rotated.await, Ok(Ok(()))));
        assert_eq!(dialler.epoch_as_opened_by(&mut listener), 1);
        assert_eq!(listener.epoch_as_opened_by(&mut dialler), 1);
    }

    #[tokio::test]
    async fn a_rotation_does_not_start_twice_nor_in_a_session_that_is_closing() {
        let mut dialler = end(SessionRole::Dialler);
        assert!(dialler.rotation.initiate(STARTED,None).is_some());
        let (done, refused) = waiter();
        assert!(dialler.rotation.initiate(STARTED,Some(done)).is_none());
        assert!(matches!(refused.await, Ok(Err(RotationError::RotationInProgress))));

        let mut closing = end(SessionRole::Dialler);
        closing.session.write().session_state = SessionState::Draining;
        let (done, refused) = waiter();
        assert!(closing.rotation.initiate(STARTED,Some(done)).is_none());
        assert!(matches!(refused.await, Ok(Err(RotationError::SessionNotEstablished))));
    }

    #[tokio::test]
    async fn an_unanswered_rotation_times_out_its_caller_once() {
        let mut dialler = end(SessionRole::Dialler);
        let (done, rotated) = waiter();
        dialler.rotation.initiate(STARTED,Some(done)).unwrap();
        let commit_deadline = crate::v4::config::Deadlines::default().rotation_commit;
        let due = STARTED + commit_deadline;
        assert_eq!(dialler.rotation.commit_due(), Some(due));
        assert!(!dialler.rotation.timed_out(STARTED));
        assert!(!dialler.rotation.timed_out(Instant::from_nanos(due.as_nanos() - 1)), "one nanosecond early");
        assert!(dialler.rotation.timed_out(due));
        assert!(matches!(rotated.await, Ok(Err(RotationError::CommitTimeout))));
        assert!(!dialler.rotation.timed_out(due + commit_deadline), "reported once");
        assert_eq!(dialler.rotation.commit_due(), None);
    }

    #[tokio::test]
    async fn a_commit_for_no_rotation_of_ours_is_refused_and_the_reader_released() {
        let (mut dialler, mut listener) = (end(SessionRole::Dialler), end(SessionRole::Listener));
        let init = dialler.rotation.initiate(STARTED,None).unwrap();
        let mut answer = Vec::new();
        listener.rotation.on_init(&mut answer, &share_of(init)).unwrap();

        let mut bystander = end(SessionRole::Dialler);
        assert!(matches!(
            bystander.rotation.on_commit(&share_of(answer.pop().unwrap())),
            Err(HandlerError::Rotation(RotationError::RotationIdMismatch))
        ));
        assert!(!bystander.settle().await);
    }
}
