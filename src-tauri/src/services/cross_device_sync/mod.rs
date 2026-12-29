//! Architecture §28.4 — cross-device sync orchestration.
//!
//! The personal DFLT record holds the subkeys defined in
//! `rekindle-types::cross_device_sync` (manifest / finished onboardings /
//! preferences / device list, then the pages of what was read). This module
//! owns:
//!
//! * record creation + opening (`record`)
//! * encrypt-then-write / read-then-decrypt for each subkey
//!   (`subkey_io`)
//! * watch-and-merge loop (`watch`)
//! * sharing what was read (`read_state`)
//! * pairing handshake (`pairing`)
//!
//! The merge rules are `rekindle_sync::cross_device`'s.

mod pairing;
mod read_state;
mod record;
mod subkey_io;
pub(crate) mod watch;

pub use pairing::{
    build_pairing_payload, generate_pairing_session, handle_pairing_app_call, PairingSession,
};
pub use record::{
    ensure_personal_sync_record, open_personal_sync_record, PersonalSyncRecordHandle,
};
pub use subkey_io::{read_document, write_document, SyncDocument};
pub use watch::start_personal_sync_watch;

#[cfg(test)]
mod tests;
