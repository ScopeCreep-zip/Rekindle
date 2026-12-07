//! Failure code registry: every named protocol failure, the range an
//! application defines its own in, and the codes this end does not know.
//!
//! A code is a `u32` whose high 16 bits are its category. Every `u32` is a
//! code: one this protocol names, one of an application's
//! ([`FailureCode::Application`], category [`APPLICATION_CATEGORY`]), or
//! one neither names ([`FailureCode::Unknown`], a later version's). A
//! frame is never refused for the code it carries: the code is what tells
//! its receiver why, and an unknown one still has its category.

/// The category of the codes applications define.
pub const APPLICATION_CATEGORY: u16 = 0x0008;

macro_rules! failure_codes {
    ($( $(#[$doc:meta])* $name:ident = $value:literal, )*) => {
        /// A failure code, as NACK, STREAM_NACK, DATAGRAM_REJECT,
        /// CHANNEL_ERROR and the frames that deny or reset carry it.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum FailureCode {
            $( $(#[$doc])* $name, )*
            /// A code an application defined: its number within
            /// [`APPLICATION_CATEGORY`]. The transport produces none and
            /// gives none a meaning.
            Application(u16),
            /// A code this end has no name for. Made only by
            /// `From<u32>`, from a value none of the others has.
            Unknown(u32),
        }

        impl FailureCode {
            /// Every code this protocol names.
            pub const ALL: &'static [Self] = &[ $( Self::$name, )* ];
        }

        impl From<FailureCode> for u32 {
            /// The code's wire value.
            fn from(code: FailureCode) -> Self {
                match code {
                    $( FailureCode::$name => $value, )*
                    FailureCode::Application(number) => (u32::from(APPLICATION_CATEGORY) << 16) | u32::from(number),
                    FailureCode::Unknown(value) => value,
                }
            }
        }

        impl From<u32> for FailureCode {
            /// The code a wire value is.
            fn from(value: u32) -> Self {
                let [high, low] = [value >> 16, value & 0xFFFF].map(|half| u16::try_from(half).expect("half of a u32 is a u16"));
                match value {
                    $( $value => Self::$name, )*
                    _ if high == APPLICATION_CATEGORY => Self::Application(low),
                    _ => Self::Unknown(value),
                }
            }
        }
    };
}

failure_codes! {
    /// Nothing failed: the reason of an orderly close or pause.
    NoError                     = 0x0000_0000,

    // ── Category 0x0001: Handshake ─────────────────────────────────
    HandshakeTimeout            = 0x0001_0001,
    HandshakeNoiseFailed        = 0x0001_0002,
    HandshakeTranscriptMismatch = 0x0001_0003,
    PeerUnregistered            = 0x0001_0004,
    PeerKeyMismatch             = 0x0001_0005,
    PeerUidDisallowed           = 0x0001_0006,
    PeerClearanceMismatch       = 0x0001_0007,
    CapabilityMismatch          = 0x0001_0008,
    WireVersionUnsupported      = 0x0001_0009,
    HandshakeInvalidCredentials = 0x0001_000A,
    PeerKeyExpired              = 0x0001_000B,
    PeerQuotaExhausted          = 0x0001_000C,
    HandshakeCipherInitFailed   = 0x0001_000D,

    // ── Category 0x0002: Cryptographic ─────────────────────────────
    AeadVerificationFailed      = 0x0002_0001,
    NonceExhausted              = 0x0002_0002,
    KeyRotationAborted          = 0x0002_0003,
    KeyRotationTimeout          = 0x0002_0004,
    GenerationConflict          = 0x0002_0005,
    RevokedKeyPresented         = 0x0002_0006,
    AuditChainDivergence        = 0x0002_0007,
    AuditReplayGraftingFailed   = 0x0002_0008,
    AuditGapUnfillable          = 0x0002_0009,
    AuditLogTruncated           = 0x0002_000A,
    AuditKeyMismatch            = 0x0002_000B,
    EnvelopeMacFailed           = 0x0002_000C,
    HeaderMacFailed             = 0x0002_000D,

    // ── Category 0x0003: Protocol structure ────────────────────────
    FrameMalformed              = 0x0003_0001,
    FrameTooLarge               = 0x0003_0002,
    FrameClassUnknown           = 0x0003_0003,
    FrameKindUnknown            = 0x0003_0004,
    FrameClassLaneMismatch      = 0x0003_0005,
    FrameDisallowedInState      = 0x0003_0006,
    SequenceWraparound          = 0x0003_0007,
    ReservedBitSet              = 0x0003_0008,
    LaneUnknown                 = 0x0003_0009,
    SequenceNonMonotonic        = 0x0003_000A,
    /// An acknowledgement, a refusal or an answer names a delivery its
    /// receiver never sent.
    DeliveryUnknown             = 0x0003_000B,

    // ── Category 0x0004: Auth / authz ──────────────────────────────
    ClearanceInsufficient       = 0x0004_0001,
    ConditionViolation          = 0x0004_0002,
    TopicUnauthorized           = 0x0004_0003,
    TopicUnknown                = 0x0004_0004,
    RouteDenied                 = 0x0004_0005,
    ReplayDetected              = 0x0004_0006,

    // ── Category 0x0005: Resource exhaustion ───────────────────────
    BackpressureExhausted       = 0x0005_0001,
    BudgetExhausted             = 0x0005_0002,
    PoolExhausted               = 0x0005_0003,
    PendingRequestsExhausted    = 0x0005_0004,
    StreamIdExhausted           = 0x0005_0005,
    SubscriptionQuotaExhausted  = 0x0005_0006,
    SubscriptionSlowConsumer    = 0x0005_0007,
    RateLimited                 = 0x0005_0008,

    // ── Category 0x0006: Application coordination ──────────────────
    AckTimeout                  = 0x0006_0001,
    /// The responder's application took the request and had not answered
    /// it at the reply time its requester stated: said by the responder's
    /// transport, which answers for it then.
    ReplyTimeout                = 0x0006_0002,
    HeartbeatTimeout            = 0x0006_0003,
    DrainTimeout                = 0x0006_0004,
    /// A suspended transfer was kept for less long than its resume took.
    ResumeWindowExpired         = 0x0006_0006,
    /// A resume restates another announcement than its transfer's OPEN
    /// made.
    ContentAnchorMismatch       = 0x0006_0008,
    ContentHashMismatch         = 0x0006_0009,
    /// Nothing is kept of the transfer a resume names.
    TransferIdUnknown           = 0x0006_000A,
    StreamAlreadyOpen           = 0x0006_000C,
    DedupCacheMiss              = 0x0006_000D,
    DedupCacheMismatch          = 0x0006_000E,
    DedupClearanceInsufficient  = 0x0006_000F,
    HandoffContentHashMismatch  = 0x0006_0010,
    HandoffSizeMismatch         = 0x0006_0011,
    HandoffMacFailed            = 0x0006_0012,
    HandoffFdMissing            = 0x0006_0013,
    HandoffTimeout              = 0x0006_0014,
    /// The listener shut down while the connection was in progress.
    ServerShutdown              = 0x0006_0015,
    /// The receiver's application abandoned the transfer.
    ReceiverAbandoned           = 0x0006_0016,
    /// The responder's application let go of the request it took without
    /// answering it (`router::Answer` dropped).
    RequestUnanswered           = 0x0006_0017,

    // ── Category 0x0007: Substrate ─────────────────────────────────
    SubstrateReadFailed         = 0x0007_0001,
    SubstrateWriteFailed        = 0x0007_0002,
    SubstrateEof                = 0x0007_0003,
    SubstrateBrokenPipe         = 0x0007_0004,
    SubstrateConnectionReset    = 0x0007_0005,
    SubstrateAllocationFailed   = 0x0007_0006,
    PeerCrashed                 = 0x0007_0007,
    ConnectionLost              = 0x0007_0008,
}

impl FailureCode {
    /// The code of a stream failure of `kind`.
    #[must_use]
    pub fn of_io(kind: std::io::ErrorKind) -> Self {
        match kind {
            std::io::ErrorKind::UnexpectedEof => Self::SubstrateEof,
            std::io::ErrorKind::BrokenPipe => Self::SubstrateBrokenPipe,
            std::io::ErrorKind::ConnectionReset => Self::SubstrateConnectionReset,
            _ => Self::ConnectionLost,
        }
    }

    /// The code's category (its high 16 bits): known for every code, the
    /// ones this end has no name for included.
    #[must_use]
    pub fn category(self) -> u16 {
        u16::try_from(u32::from(self) >> 16).expect("the high half of a u32 is a u16")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_code_round_trips_and_is_listed_once() {
        for (i, code) in FailureCode::ALL.iter().enumerate() {
            assert_eq!(FailureCode::from(u32::from(*code)), *code);
            assert!(!FailureCode::ALL[i + 1..].contains(code), "{code:?} listed twice");
        }
    }

    #[test]
    fn every_value_is_a_code_with_its_category() {
        let applications = FailureCode::from(0x0008_0042);
        assert_eq!(applications, FailureCode::Application(0x42));
        assert_eq!((u32::from(applications), applications.category()), (0x0008_0042, APPLICATION_CATEGORY));

        // A later version's code in a category this end knows.
        let later = FailureCode::from(0x0005_00FF);
        assert_eq!(later, FailureCode::Unknown(0x0005_00FF));
        assert_eq!((u32::from(later), later.category()), (0x0005_00FF, FailureCode::RateLimited.category()));
        assert_eq!((FailureCode::from(0), u32::from(FailureCode::NoError)), (FailureCode::NoError, 0));
    }
}
