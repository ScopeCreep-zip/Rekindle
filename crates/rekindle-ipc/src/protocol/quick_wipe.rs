//! The quick wipe (plan E7.1), carried as `IpcRequest::QuickWipe`: arming it
//! with a duress passphrase and a panic shortcut, disarming it, and the
//! shortcut's own trigger.
//!
//! Each request is a type here, with its answer, its name, its lane and who
//! may send it stated once, beside it ([`Request`](super::Request)). Every
//! frontend learns the armed state from `SystemEvent::QuickWipeChanged`, so
//! none of these answers with it. No agent arms, disarms or triggers.

use rekindle_types::passphrase::Passphrase;

use super::request::{domain, request};

request! {
    /// Arm the quick wipe. Protected. The duress passphrase goes into the
    /// vault header; typed at any passphrase prompt, it wipes. The panic
    /// shortcut, when given, is stored for the desktop to register.
    Arm { duress_passphrase: Passphrase, shortcut: Option<String> },
    "QuickWipeArm", Write, Admin, None => ()
}

/// Never the duress passphrase.
impl std::fmt::Debug for Arm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Arm")
            .field("duress_passphrase", &super::REDACTED)
            .field("shortcut", &self.shortcut)
            .finish()
    }
}

request! {
    /// Disarm the quick wipe. Protected.
    #[derive(Debug)]
    Disarm,
    "QuickWipeDisarm", Write, Admin, None => ()
}

request! {
    /// The panic shortcut's wipe. Routine, with no review; refused with 409
    /// while no shortcut is armed.
    #[derive(Debug)]
    Trigger,
    "QuickWipeTrigger", Exclusive, Authenticated, None => ()
}

domain! {
    /// A quick-wipe request. The order is the wire: a request is added at
    /// the end.
    QuickWipeRequest in QuickWipe {
        Arm,
        Disarm,
        Trigger,
    }
}
