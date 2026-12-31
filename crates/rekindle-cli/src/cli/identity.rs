//! Identity and status CLI types.

use std::path::PathBuf;

use clap::{Args, Subcommand};

/// Arguments for `rekindle init`.
#[derive(Args)]
pub struct InitArgs {
    /// Display name for your profile.
    #[arg(long)]
    pub display_name: Option<String>,

    /// Read the passphrase from this file (`-` for stdin) instead of a
    /// prompt. Never pass a passphrase as a flag value.
    #[arg(long)]
    pub passphrase_file: Option<PathBuf>,

    /// Also export identity bundle on creation.
    #[arg(long)]
    pub export_identity: Option<PathBuf>,

    /// Factory reset — destroy all local data.
    /// Named to be unmistakable in shell history.
    #[arg(long)]
    pub wipe_all_data: bool,
}

/// Arguments for `rekindle unlock`.
#[derive(Args)]
pub struct UnlockArgs {
    /// The identity to unlock (a public key from `rekindle identity list`);
    /// optional when the device holds one identity.
    #[arg(long)]
    pub identity: Option<String>,

    /// Read the passphrase from this file (`-` for stdin) instead of a
    /// prompt. Never pass a passphrase as a flag value.
    #[arg(long)]
    pub passphrase_file: Option<PathBuf>,
}

/// Arguments for `rekindle status`.
#[derive(Args)]
pub struct StatusArgs {
    /// Run diagnostic checks (node, crypto, network, storage, all).
    #[arg(long, num_args = 0..=1, default_missing_value = "all")]
    pub doctor: Option<String>,

    /// Exit with 1 when a doctor check warns, 2 when one fails.
    #[arg(long, requires = "doctor", conflicts_with = "watch")]
    pub exit_code: bool,

    /// Show it again every 2 seconds until Ctrl-C.
    #[arg(long)]
    pub watch: bool,
}

/// `rekindle identity ssh`.
#[derive(Subcommand)]
pub enum SshCmd {
    /// Let a key of your SSH agent open the unlocked identity. Whoever can
    /// use that agent can then unlock Rekindle, a host you forward it to
    /// included.
    Enroll {
        /// The key's fingerprint, as `ssh-add -l` shows it; optional when the
        /// agent holds one key.
        #[arg(long)]
        key: Option<String>,
        /// Read the passphrase from this file (`-` for stdin).
        #[arg(long)]
        passphrase_file: Option<PathBuf>,
    },

    /// The keys that open the unlocked identity.
    List,

    /// Revoke an SSH key.
    Revoke {
        /// Its fingerprint (`rekindle identity ssh list`).
        key: String,
        /// Read the passphrase from this file (`-` for stdin).
        #[arg(long)]
        passphrase_file: Option<PathBuf>,
    },
}

/// `rekindle identity keyring`.
#[derive(Subcommand)]
pub enum KeyringCmd {
    /// Let this system's keyring open the unlocked identity. Whoever can use
    /// the keyring while it is unlocked can then unlock Rekindle.
    Enroll {
        /// Read the passphrase from this file (`-` for stdin).
        #[arg(long)]
        passphrase_file: Option<PathBuf>,
    },

    /// Whether the keyring opens the unlocked identity.
    Status,

    /// Revoke the keyring.
    Revoke {
        /// Read the passphrase from this file (`-` for stdin).
        #[arg(long)]
        passphrase_file: Option<PathBuf>,
    },
}

/// Identity management subcommands.
#[derive(Subcommand)]
pub enum IdentityCmd {
    /// Show local identity (pubkey, display name, DHT keys).
    Show,

    /// The identities on this device.
    List,

    /// Export the unlocked identity as an archive sealed by its
    /// passphrase (its vault), for another device.
    Export {
        /// Output file path (written owner-only).
        path: PathBuf,
        /// Read the passphrase from this file (`-` for stdin).
        #[arg(long)]
        passphrase_file: Option<PathBuf>,
    },

    /// Import an identity archive (device migration); it stays locked.
    Import {
        /// Input file path.
        path: PathBuf,
        /// Read the passphrase from this file (`-` for stdin).
        #[arg(long)]
        passphrase_file: Option<PathBuf>,
    },

    /// Rotate the unlocked identity's Ed25519 keypair; the daemon is left
    /// locked, and the identity unlocks under its new key.
    Rotate {
        /// Read the passphrase from this file (`-` for stdin).
        #[arg(long)]
        passphrase_file: Option<PathBuf>,
    },

    /// SSH keys that open the unlocked identity without its passphrase.
    #[command(subcommand)]
    Ssh(SshCmd),

    /// This system's keyring, which opens the unlocked identity without its
    /// passphrase.
    #[command(subcommand)]
    Keyring(KeyringCmd),

    /// Delete an identity from this device (the host asks for its
    /// passphrase).
    Delete {
        /// The identity's public key (`rekindle identity list`).
        identity: String,
        /// Read the passphrase from this file (`-` for stdin).
        #[arg(long)]
        passphrase_file: Option<PathBuf>,
    },
}
