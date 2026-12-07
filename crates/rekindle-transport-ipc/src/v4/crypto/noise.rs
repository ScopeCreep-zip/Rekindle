//! Noise IK prologue construction, keypair generation, and builder helpers.

use crate::v4::socket::PeerCredentials;
use crate::v4::wire::constants::PROLOGUE_PREFIX;
use super::resolver::noise_builder;

/// Noise IK protocol parameters — AES-256-GCM with SHA-256 via aws-lc-rs resolver.
pub const NOISE_PARAMS: &str = "Noise_IK_25519_AESGCM_SHA256";

#[derive(Debug)]
pub enum PrologueError {
    PidZero { which: &'static str },
}

impl std::fmt::Display for PrologueError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PidZero { which } => write!(f, "the {which} end's pid is 0"),
        }
    }
}

impl std::error::Error for PrologueError {}

#[derive(Debug)]
pub enum NoiseError {
    /// A static keypair could not be generated.
    Keygen(snow::Error),
    /// The handshake state could not be built: `step` refused its input.
    Builder { step: &'static str, source: snow::Error },
}

impl std::fmt::Display for NoiseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Keygen(_) => f.write_str("noise keypair generation failed"),
            Self::Builder { step, .. } => write!(f, "noise handshake not built: {step}"),
        }
    }
}

impl std::error::Error for NoiseError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Keygen(source) | Self::Builder { source, .. } => Some(source),
        }
    }
}

/// Build the canonical credential prologue for the Noise IK handshake from
/// this end's credentials and its peer's.
///
/// Both ends must build the same bytes from their own view: each holds its
/// own pid and the kernel's report of the other's. Where the platform
/// reports peer pids, both views carry both pids and the prologue binds
/// them:
///
/// `"RTI-IPC-v1:{lower_pid}:{lower_uid}:{higher_pid}:{higher_uid}"`,
/// ordered by pid, then uid: one process can hold both ends under
/// different uids (Linux credentials are per thread).
///
/// Where it does not (`PeerCredentials::pid` is `None`, as on DragonFly,
/// AIX and QNX), neither end can bind the other's pid, so neither binds
/// any:
///
/// `"RTI-IPC-v1:-:{lower_uid}:-:{higher_uid}"`, ordered by uid.
///
/// Both ends share one kernel, so both take the same form. A pid of 0 is
/// refused.
///
/// # Errors
///
/// `PidZero` when either pid is 0.
pub fn build_prologue(
    local: PeerCredentials,
    remote: PeerCredentials,
) -> Result<Vec<u8>, PrologueError> {
    if local.pid == Some(0) {
        return Err(PrologueError::PidZero { which: "local" });
    }
    if remote.pid == Some(0) {
        return Err(PrologueError::PidZero { which: "remote" });
    }

    let prologue = if let (Some(local_pid), Some(remote_pid)) = (local.pid, remote.pid) {
        let (local, remote) = ((local_pid, local.uid), (remote_pid, remote.uid));
        let ((lower_pid, lower_uid), (higher_pid, higher_uid)) = (local.min(remote), local.max(remote));
        format!("{PROLOGUE_PREFIX}{lower_pid}:{lower_uid}:{higher_pid}:{higher_uid}")
    } else {
        let (lower_uid, higher_uid) = (local.uid.min(remote.uid), local.uid.max(remote.uid));
        format!("{PROLOGUE_PREFIX}-:{lower_uid}:-:{higher_uid}")
    };
    Ok(prologue.into_bytes())
}

/// An end's Noise IK static keypair, as a session is given it: the private
/// half is wiped when this is dropped, however it is dropped. `snow`'s own
/// keypair leaves it in freed memory.
///
/// It reads as the keypair it holds (`public`, `private`). An application
/// that keeps its key in a file or a keyring makes one from what it read
/// (`From<snow::Keypair>`), which takes the bytes over: no copy of the
/// private half is left behind by the conversion.
pub struct StaticKeypair(snow::Keypair);

/// The bytes of an X25519 key: each half of a static keypair is this long.
pub const KEY_LEN: usize = 32;

/// A half given for a static keypair that is not a key's length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotAKey {
    /// Which half: `"private"` or `"public"`.
    pub half: &'static str,
    /// Its length, in bytes.
    pub len: usize,
}

impl std::fmt::Display for NotAKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the {} half is {} bytes, and a key is {KEY_LEN}", self.half, self.len)
    }
}

impl std::error::Error for NotAKey {}

impl StaticKeypair {
    /// The keypair whose halves are `private` and `public`, as an
    /// application read them from where it keeps them. It takes the
    /// private half's allocation over: the conversion leaves no copy of
    /// it, and it is wiped with the keypair. This is how a crate that does
    /// not build against this crate's own `snow` makes one.
    ///
    /// # Errors
    ///
    /// [`NotAKey`] for a half of another length. The private half given
    /// is wiped before it is let go of.
    pub fn from_halves(mut private: Vec<u8>, public: Vec<u8>) -> Result<Self, NotAKey> {
        let wrong = [("private", private.len()), ("public", public.len())].into_iter().find(|(_, len)| *len != KEY_LEN);
        if let Some((half, len)) = wrong {
            zeroize::Zeroize::zeroize(private.as_mut_slice());
            return Err(NotAKey { half, len });
        }
        Ok(Self(snow::Keypair { private, public }))
    }

    /// Wipe the private half where it lies. Its length is kept: a wiped
    /// key is 32 zero bytes, not an empty one.
    fn wipe(&mut self) {
        zeroize::Zeroize::zeroize(self.0.private.as_mut_slice());
    }
}

impl std::ops::Deref for StaticKeypair {
    type Target = snow::Keypair;

    fn deref(&self) -> &snow::Keypair {
        &self.0
    }
}

impl From<snow::Keypair> for StaticKeypair {
    fn from(keypair: snow::Keypair) -> Self {
        Self(keypair)
    }
}

impl Drop for StaticKeypair {
    fn drop(&mut self) {
        self.wipe();
    }
}

/// The public half only.
impl std::fmt::Debug for StaticKeypair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StaticKeypair").field("public", &self.0.public).finish_non_exhaustive()
    }
}

/// Generate a Noise IK X25519 static keypair using the aws-lc-rs resolver.
///
/// # Errors
///
/// `Keygen` when the resolver cannot generate one.
pub fn generate_keypair() -> Result<StaticKeypair, NoiseError> {
    noise_builder(NOISE_PARAMS).generate_keypair().map(StaticKeypair).map_err(NoiseError::Keygen)
}

/// A builder step's refusal, named.
fn refused(step: &'static str) -> impl FnOnce(snow::Error) -> NoiseError {
    move |source| NoiseError::Builder { step, source }
}

/// Build a Noise IK initiator (dialler) handshake state.
///
/// The initiator knows the responder's static public key in advance.
pub fn build_initiator(
    local_private_key: &[u8],
    remote_public_key: &[u8],
    prologue: &[u8],
) -> Result<snow::HandshakeState, NoiseError> {
    noise_builder(NOISE_PARAMS)
        .local_private_key(local_private_key)
        .map_err(refused("local key"))?
        .remote_public_key(remote_public_key)
        .map_err(refused("remote key"))?
        .prologue(prologue)
        .map_err(refused("prologue"))?
        .build_initiator()
        .map_err(refused("initiator"))
}

/// Build a Noise IK responder (listener) handshake state.
pub fn build_responder(
    local_private_key: &[u8],
    prologue: &[u8],
) -> Result<snow::HandshakeState, NoiseError> {
    noise_builder(NOISE_PARAMS)
        .local_private_key(local_private_key)
        .map_err(refused("local key"))?
        .prologue(prologue)
        .map_err(refused("prologue"))?
        .build_responder()
        .map_err(refused("responder"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn creds(pid: Option<u32>, uid: u32) -> PeerCredentials {
        PeerCredentials { pid, uid }
    }

    #[test]
    fn both_ends_bind_both_pids_ordered_by_pid() {
        let dialler = creds(Some(200), 1000);
        let listener = creds(Some(100), 1001);
        let from_dialler = build_prologue(dialler, listener).unwrap();
        let from_listener = build_prologue(listener, dialler).unwrap();
        assert_eq!(from_dialler, b"RTI-IPC-v1:100:1001:200:1000");
        assert_eq!(from_dialler, from_listener);
    }

    #[test]
    fn without_peer_pids_both_ends_bind_only_uids_ordered_by_uid() {
        // Each end knows its own pid; the platform reports neither peer's.
        let dialler_view = build_prologue(creds(Some(200), 1001), creds(None, 1000)).unwrap();
        let listener_view = build_prologue(creds(Some(100), 1000), creds(None, 1001)).unwrap();
        assert_eq!(dialler_view, b"RTI-IPC-v1:-:1000:-:1001");
        assert_eq!(dialler_view, listener_view);
    }

    #[test]
    fn equal_pids_give_one_prologue_from_both_ends() {
        let dialler = creds(Some(7), 42);
        let listener = creds(Some(7), 43);
        let from_dialler = build_prologue(dialler, listener).unwrap();
        assert_eq!(from_dialler, build_prologue(listener, dialler).unwrap());
        assert_eq!(from_dialler, b"RTI-IPC-v1:7:42:7:43");
    }

    #[test]
    fn a_static_keypairs_private_half_is_wiped_where_it_lies() {
        let mut keypair = generate_keypair().unwrap();
        let public = keypair.public.clone();
        assert_eq!(keypair.private.len(), 32);
        assert_ne!(keypair.private, [0; 32], "a generated key is not all zero");
        // What its drop does.
        keypair.wipe();
        assert_eq!(keypair.private, [0; 32]);
        assert_eq!(keypair.public, public, "the public half is no secret");
        assert!(!format!("{keypair:?}").contains("private"), "its private half is not printed");
    }

    #[test]
    fn a_keypair_is_made_from_its_two_halves_and_from_nothing_shorter_or_longer() {
        let generated = generate_keypair().unwrap();
        let made = StaticKeypair::from_halves(generated.private.clone(), generated.public.clone()).unwrap();
        assert_eq!((&made.private, &made.public), (&generated.private, &generated.public));

        let short = StaticKeypair::from_halves(vec![7; KEY_LEN - 1], generated.public.clone()).unwrap_err();
        assert_eq!(short, NotAKey { half: "private", len: KEY_LEN - 1 });
        let long = StaticKeypair::from_halves(generated.private.clone(), vec![7; KEY_LEN + 1]).unwrap_err();
        assert_eq!(long, NotAKey { half: "public", len: KEY_LEN + 1 });
    }

    #[test]
    fn a_zero_pid_is_refused() {
        assert!(matches!(
            build_prologue(creds(Some(0), 1000), creds(Some(1), 1000)),
            Err(PrologueError::PidZero { which: "local" })
        ));
        assert!(matches!(
            build_prologue(creds(Some(1), 1000), creds(Some(0), 1000)),
            Err(PrologueError::PidZero { which: "remote" })
        ));
    }
}
