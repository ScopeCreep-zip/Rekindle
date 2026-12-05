//! HKDF key derivation — the 9 keys of an epoch from its one secret.

use aws_lc_rs::hkdf::{Salt, HKDF_SHA256, KeyType};

use crate::v4::session::SessionRole;
use crate::v4::wire::constants::{
    DIRECTION_ID_D2L, DIRECTION_ID_L2D,
    LABEL_ENVELOPE_D2L, LABEL_ENVELOPE_L2D,
    LABEL_HEADER_D2L, LABEL_HEADER_L2D,
    LABEL_STREAM_D2L, LABEL_STREAM_L2D,
    LABEL_AUDIT_D2L, LABEL_AUDIT_L2D,
    LABEL_HANDOFF,
};

/// The secret one key epoch's keys are derived from. It exists only as the
/// output of a key agreement: the handshake's for the first epoch
/// ([`Self::of_handshake`]), a rotation's for each later one
/// ([`Self::rotated`]). A handshake hash is not one: it is computable from
/// the handshake's messages.
#[derive(Clone, zeroize::ZeroizeOnDrop)]
pub struct EpochSecret([u8; 32]);

impl std::fmt::Debug for EpochSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("EpochSecret(..)")
    }
}

impl EpochSecret {
    /// A secret from 32 secret bytes the caller already holds.
    #[must_use]
    pub fn new(secret: [u8; 32]) -> Self {
        Self(secret)
    }

    /// The first epoch's secret: HKDF-SHA256 of the two keys the Noise
    /// handshake split into, salted with its handshake hash. Distinct from
    /// those keys, which sealed the HELLO exchange.
    #[must_use]
    pub fn of_handshake(split: &([u8; 32], [u8; 32]), handshake_hash: &[u8; 32]) -> Self {
        let mut ikm = zeroize::Zeroizing::new([0u8; 64]);
        ikm[..32].copy_from_slice(&split.0);
        ikm[32..].copy_from_slice(&split.1);
        let prk = Salt::new(HKDF_SHA256, handshake_hash).extract(&*ikm);
        Self(hkdf_expand(&prk, &[LABEL_SESSION_ROOT.as_bytes()]))
    }

    /// The next epoch's secret after a rotation: HKDF-SHA256 of the
    /// rotation's key agreement output `agreed`, salted with this epoch's
    /// secret, bound to the rotation's transcript (`context`). Recovering
    /// it takes both this epoch's secret and one of the rotation's
    /// ephemeral private keys.
    #[must_use]
    pub fn rotated(&self, agreed: &[u8], context: &[u8]) -> Self {
        let prk = Salt::new(HKDF_SHA256, &self.0).extract(agreed);
        Self(hkdf_expand(&prk, &[LABEL_ROTATION.as_bytes(), context]))
    }
}

const LABEL_SESSION_ROOT: &str = "rekindle-transport-ipc v4 session root";
const LABEL_ROTATION: &str = "rekindle-transport-ipc v4 key rotation";

/// All symmetric keys of one epoch. Wiped when dropped; never printed.
#[derive(zeroize::ZeroizeOnDrop)]
pub struct DerivedKeys {
    pub envelope_d2l: [u8; 32],
    pub envelope_l2d: [u8; 32],
    pub header_d2l: [u8; 32],
    pub header_l2d: [u8; 32],
    pub stream_d2l: [u8; 32],
    pub stream_l2d: [u8; 32],
    pub audit_d2l: [u8; 32],
    pub audit_l2d: [u8; 32],
    pub handoff: [u8; 32],
}

/// Length specifier for HKDF expand — tells aws-lc-rs to produce 32 bytes.
struct HkdfLen;

impl KeyType for HkdfLen {
    fn len(&self) -> usize { 32 }
}

/// 32 bytes of `prk` expanded under `info`, its parts taken in order.
fn hkdf_expand(prk: &aws_lc_rs::hkdf::Prk, info: &[&[u8]]) -> [u8; 32] {
    let okm = prk.expand(info, HkdfLen).expect("32 bytes is within HKDF-SHA256's output limit");
    let mut out = [0u8; 32];
    okm.fill(&mut out).expect("the output is the 32 bytes asked for");
    out
}

/// One of an epoch's keys: `prk` expanded under the key's label.
fn labelled(prk: &aws_lc_rs::hkdf::Prk, label: &str) -> [u8; 32] {
    hkdf_expand(prk, &[label.as_bytes()])
}

impl std::fmt::Debug for DerivedKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DerivedKeys(..)")
    }
}

impl std::fmt::Debug for DirectionKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "DirectionKeys({:?}, ..)", self.direction_id)
    }
}

/// The keys of one direction of a session, with the direction's id (bound
/// into every nonce sealed under them). Wiped when dropped; never printed.
#[derive(zeroize::ZeroizeOnDrop)]
pub struct DirectionKeys {
    pub envelope: [u8; 32],
    pub header: [u8; 32],
    pub stream: [u8; 32],
    pub audit: [u8; 32],
    #[zeroize(skip)]
    pub direction_id: [u8; 4],
}

impl DerivedKeys {
    /// The keys of what the dialler sends.
    #[must_use]
    pub fn dialler_to_listener(&self) -> DirectionKeys {
        DirectionKeys {
            envelope: self.envelope_d2l,
            header: self.header_d2l,
            stream: self.stream_d2l,
            audit: self.audit_d2l,
            direction_id: DIRECTION_ID_D2L,
        }
    }

    /// The keys of what the listener sends.
    #[must_use]
    pub fn listener_to_dialler(&self) -> DirectionKeys {
        DirectionKeys {
            envelope: self.envelope_l2d,
            header: self.header_l2d,
            stream: self.stream_l2d,
            audit: self.audit_l2d,
            direction_id: DIRECTION_ID_L2D,
        }
    }

    /// The keys of what a peer in `role` sends.
    #[must_use]
    pub fn outbound(&self, role: SessionRole) -> DirectionKeys {
        match role {
            SessionRole::Dialler => self.dialler_to_listener(),
            SessionRole::Listener => self.listener_to_dialler(),
        }
    }

    /// The keys of what a peer in `role` receives.
    #[must_use]
    pub fn inbound(&self, role: SessionRole) -> DirectionKeys {
        match role {
            SessionRole::Dialler => self.listener_to_dialler(),
            SessionRole::Listener => self.dialler_to_listener(),
        }
    }

    /// The 9 keys of one epoch, each HKDF-SHA256 of the epoch's `secret`
    /// under its own label.
    #[must_use]
    pub fn derive(secret: &EpochSecret) -> Self {
        let salt = Salt::new(HKDF_SHA256, &[]);
        let prk = salt.extract(&secret.0);

        Self {
            envelope_d2l: labelled(&prk, LABEL_ENVELOPE_D2L),
            envelope_l2d: labelled(&prk, LABEL_ENVELOPE_L2D),
            header_d2l: labelled(&prk, LABEL_HEADER_D2L),
            header_l2d: labelled(&prk, LABEL_HEADER_L2D),
            stream_d2l: labelled(&prk, LABEL_STREAM_D2L),
            stream_l2d: labelled(&prk, LABEL_STREAM_L2D),
            audit_d2l: labelled(&prk, LABEL_AUDIT_D2L),
            audit_l2d: labelled(&prk, LABEL_AUDIT_L2D),
            handoff: labelled(&prk, LABEL_HANDOFF),
        }
    }
}
