//! In-process handshake between a dialler and a listener over
//! `tokio::io::duplex`, for handshake and admission tests.

use std::time::Duration;

use crate::v4::crypto::noise::{build_prologue, generate_keypair};
use crate::v4::session::admission::{PeerAdmission, PeerPair, SameUid};
use crate::v4::session::handshake::{
    dialler_handshake, listener_handshake, HandshakeConfig, HandshakeError, HandshakeResult,
};
use crate::v4::socket::PeerCredentials;
use crate::v4::wire::clearance::Clearance;

/// Listener pid 200, dialler pid 100, both uid 1000.
const PEERS: PeerPair = PeerPair {
    local: PeerCredentials { pid: Some(200), uid: 1000 },
    remote: PeerCredentials { pid: Some(100), uid: 1000 },
};

/// Any key of the listener's user; the clearance is left to the configs.
const SAME_USER: SameUid = SameUid { clearance: Clearance::TopSecret };

/// The listener side of a [`Handshake`].
enum Listener<'a> {
    Answering { config: HandshakeConfig, admission: &'a dyn PeerAdmission },
    /// Reads nothing; its end of the stream stays open until the dialler
    /// returns, so the dialler meets its deadline.
    Silent,
}

/// One handshake: each side runs on its own end of a duplex stream, which
/// it drops when it returns. The prologue is `build_prologue` of the peers.
pub struct Handshake<'a> {
    dialler_keypair: snow::Keypair,
    dialler: HandshakeConfig,
    dialled_key: Option<Vec<u8>>,
    listener: Listener<'a>,
    peers: PeerPair,
}

/// Each side's result, apart.
#[derive(Debug)]
pub struct Sides {
    pub dialler: Result<HandshakeResult, HandshakeError>,
    /// `None` for a silent listener.
    pub listener: Option<Result<HandshakeResult, HandshakeError>>,
}

impl Handshake<'static> {
    /// A dialler and a listener admitting any key of its own user.
    #[must_use]
    pub fn new(dialler: HandshakeConfig, listener: HandshakeConfig) -> Self {
        Handshake::admitting(dialler, listener, &SAME_USER)
    }

    /// A dialler whose listener never answers.
    #[must_use]
    pub fn unanswered(dialler: HandshakeConfig) -> Self {
        Handshake::with_listener(dialler, Listener::Silent)
    }
}

impl<'a> Handshake<'a> {
    /// A dialler and a listener deciding under `admission`.
    #[must_use]
    pub fn admitting(
        dialler: HandshakeConfig,
        listener: HandshakeConfig,
        admission: &'a dyn PeerAdmission,
    ) -> Self {
        Self::with_listener(dialler, Listener::Answering { config: listener, admission })
    }

    fn with_listener(dialler: HandshakeConfig, listener: Listener<'a>) -> Self {
        Self {
            dialler_keypair: generate_keypair().expect("fixture dialler keypair"),
            dialler,
            dialled_key: None,
            listener,
            peers: PEERS,
        }
    }

    /// The dialler's static keypair, in place of a fresh one.
    #[must_use]
    pub fn dialler_keypair(mut self, keypair: snow::Keypair) -> Self {
        self.dialler_keypair = keypair;
        self
    }

    /// The key the dialler dials, in place of the listener's.
    #[must_use]
    pub fn dialling(mut self, key: Vec<u8>) -> Self {
        self.dialled_key = Some(key);
        self
    }

    /// Both ends' kernel credentials, from the listener's view.
    #[must_use]
    pub fn peers(mut self, peers: PeerPair) -> Self {
        self.peers = peers;
        self
    }

    /// Both sides' deadline.
    #[must_use]
    pub fn deadline(mut self, deadline: Duration) -> Self {
        self.dialler = self.dialler.with_deadline(deadline);
        if let Listener::Answering { config, .. } = &mut self.listener {
            config.deadline = deadline;
        }
        self
    }

    /// # Panics
    ///
    /// When the listener keypair cannot be generated or the peers carry a
    /// zero pid.
    pub async fn run(self) -> Sides {
        let Self { dialler_keypair, dialler, dialled_key, listener, peers } = self;
        let listener_keypair = generate_keypair().expect("fixture listener keypair");
        let dialled_key = dialled_key.unwrap_or_else(|| listener_keypair.public.clone());
        let prologue = build_prologue(peers.local, peers.remote).expect("fixture peers' pids are non-zero");
        let prologue = prologue.as_slice();
        let (dialler_end, listener_end) = tokio::io::duplex(65536);

        let dialler = async move {
            let mut stream = dialler_end;
            dialler_handshake(&mut stream, &dialler_keypair, &dialled_key, dialler, prologue).await
        };
        match listener {
            Listener::Answering { config, admission } => {
                let listener = async move {
                    let mut stream = listener_end;
                    listener_handshake(&mut stream, &listener_keypair, config, admission, peers, prologue).await
                };
                let (dialler, listener) = tokio::join!(dialler, listener);
                Sides { dialler, listener: Some(listener) }
            }
            Listener::Silent => {
                let dialler = dialler.await;
                drop(listener_end);
                Sides { dialler, listener: None }
            }
        }
    }
}

impl Sides {
    /// Both results.
    ///
    /// # Panics
    ///
    /// For a silent listener.
    #[must_use]
    pub fn answered(self) -> (Result<HandshakeResult, HandshakeError>, Result<HandshakeResult, HandshakeError>) {
        (self.dialler, self.listener.expect("the listener answered"))
    }

    /// Both established sessions, dialler first.
    ///
    /// # Panics
    ///
    /// When either side failed or the listener was silent.
    #[must_use]
    pub fn established(self) -> (HandshakeResult, HandshakeResult) {
        match self.answered() {
            (Ok(dialler), Ok(listener)) => (dialler, listener),
            (dialler, listener) => panic!("handshake not established: dialler {dialler:?}, listener {listener:?}"),
        }
    }
}
