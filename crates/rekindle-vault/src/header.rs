//! The vault header `{vault}.hdr`: one keyslot for each factor that opens the
//! vault, readable before the vault itself.
//!
//! The vault's master key is random. Each factor, the passphrase and every
//! SSH key enrolled, is a recipient of it, as in age: it has an X25519 key
//! pair of its own, and the master key is sealed to the public half. What the
//! factor itself protects is only its lock, the private half sealed under a
//! key made from the passphrase or from the SSH key's signature.
//!
//! So the master key can be replaced for every factor without asking any of
//! them for anything, which is what taking one away needs: whoever kept an
//! older header can still open the master key that header sealed, and that
//! key must stop opening the data ([`crate::VaultStore::revoke_key`]). LUKS
//! needs every remaining passphrase for the same step.
//!
//! A seal is HPKE in Auth mode, from the vault's own sealing key. Its public
//! half is inside every lock, so only something that has been inside the
//! vault can seal a master key a factor accepts. Nothing here is secret: a
//! lock opens only with its factor, and an SSH key is named by a salted hash,
//! so a header does not say whose key it is.
//!
//! Layout (little-endian): `b"RKVH"`, version `4`, the number of SSH keys (u8),
//! whether the master key is being replaced (u8), a zero byte, `m_cost` KiB,
//! `t_cost`, `p_cost`, output length (4 × u32), the 32-byte salt, the 32-byte
//! duress salt, the 32-byte duress tag, the generation (u64), the passphrase's
//! keyslot, each SSH key's 32-byte id and keyslot, the wrap of the master key
//! being replaced if there is one, the 32-byte MAC, the 32-byte checksum. A
//! keyslot is its 92-byte lock, its 32-byte public key and the 80-byte seal.
//!
//! The checksum tells a damaged file from a wrong passphrase. The MAC, keyed by
//! the master key, finds a header changed behind our back, and binds the
//! replaced master key to the one that replaces it. An old header put back
//! whole passes both, so the vault remembers the generation it last saw
//! ([`crate::VaultStore`]).
//!
//! An unarmed header holds random bytes in the duress pair ([`crate::duress`]),
//! so it does not show whether a duress passphrase exists. A header of an
//! earlier version is refused: vaults reset with the schema.

use std::path::{Path, PathBuf};

use rand::RngCore;
use rekindle_secrets::hpke;
use rekindle_secrets::locked::LockedBox;
use rekindle_types::domains;
use zeroize::Zeroizing;

use crate::error::VaultError;
use crate::seal::{self, NONCE_LEN};

const MAGIC: &[u8; 4] = b"RKVH";
const HEADER_VERSION: u8 = 4;
const MASTER_LEN: usize = 32;
const TAG_LEN: usize = 16;
/// Nonce, then a keyslot's private key, the sealing key's public half, and the
/// AES-GCM tag.
const LOCK_LEN: usize = NONCE_LEN + 64 + TAG_LEN;
/// The encapsulated key, then the master key and its tag.
const SEAL_LEN: usize = hpke::ENC_LEN + MASTER_LEN + hpke::TAG_LEN;
const KEYSLOT_LEN: usize = LOCK_LEN + 32 + SEAL_LEN;
/// Nonce, then the replaced master key and its AES-GCM tag.
const WRAP_LEN: usize = NONCE_LEN + MASTER_LEN + TAG_LEN;
const ID_LEN: usize = 32;
/// Everything before the first SSH key.
const FIXED_LEN: usize = 128 + KEYSLOT_LEN;
/// The MAC and the checksum.
const TRAILER_LEN: usize = 64;
/// The most SSH keys one vault takes.
pub const MAX_KEYS: usize = 16;

#[cfg(test)]
thread_local! {
    /// The Argon2id derivations this thread ran (the duress timing-parity
    /// test, `crate::duress`).
    pub(crate) static STRETCHES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// How a passphrase is stretched with Argon2id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stretch {
    pub m_cost_kib: u32,
    pub t_cost: u32,
    pub p_cost: u32,
    pub output_len: u32,
}

impl Default for Stretch {
    /// RFC 9106 §4's second recommended option (64 MiB, 3 passes, 4 lanes),
    /// with 64 bytes of output.
    fn default() -> Self {
        Self {
            m_cost_kib: 65_536,
            t_cost: 3,
            p_cost: 4,
            output_len: 64,
        }
    }
}

impl Stretch {
    /// `Argon2id(passphrase, salt)`, `output_len` bytes.
    ///
    /// # Errors
    /// Parameters `argon2` refuses (a corrupt header).
    pub fn run(self, passphrase: &str, salt: &[u8; 32]) -> Result<Zeroizing<Vec<u8>>, VaultError> {
        let kdf = |e: argon2::Error| VaultError::Kdf(e.to_string());
        let params = argon2::Params::new(
            self.m_cost_kib,
            self.t_cost,
            self.p_cost,
            Some(self.output_len as usize),
        )
        .map_err(kdf)?;
        let argon =
            argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params);
        let mut out = Zeroizing::new(vec![0u8; self.output_len as usize]);
        #[cfg(test)]
        STRETCHES.with(|n| n.set(n.get() + 1));
        argon
            .hash_password_into(passphrase.as_bytes(), salt, &mut out)
            .map_err(kdf)?;
        Ok(out)
    }
}

fn hpke_failed(e: rekindle_types::error::CryptoError) -> VaultError {
    VaultError::Aead(e.to_string())
}

/// The header's record for one factor: a recipient of the master key.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Keyslot {
    /// Its private key and the sealing key's public half, sealed under the
    /// key the factor gives.
    lock: [u8; LOCK_LEN],
    public: [u8; 32],
    /// The master key, sealed to `public`.
    sealed: [u8; SEAL_LEN],
}

impl Keyslot {
    /// A new keyslot, locked under `key`. `aad` names it, so neither its lock
    /// nor its seal opens for another.
    fn new(
        key: &[u8; 32],
        aad: &[u8],
        sealing: &[u8; 32],
        master: &[u8; MASTER_LEN],
    ) -> Result<Self, VaultError> {
        let mut private = Zeroizing::new([0u8; 32]);
        rand::rngs::OsRng.fill_bytes(&mut *private);
        let public = hpke::public_key(&private);
        let mut inside = Zeroizing::new([0u8; 64]);
        let (first, pinned) = inside.split_at_mut(32);
        first.copy_from_slice(&*private);
        pinned.copy_from_slice(&hpke::public_key(sealing));
        let (nonce, locked) = seal::seal(key, aad, &*inside)?;
        let mut lock = [0u8; LOCK_LEN];
        let (head, tail) = lock.split_at_mut(NONCE_LEN);
        head.copy_from_slice(&nonce);
        tail.copy_from_slice(&locked);
        let mut slot = Self {
            lock,
            public,
            sealed: [0u8; SEAL_LEN],
        };
        slot.seal(aad, sealing, master)?;
        Ok(slot)
    }

    /// Seal `master` to this keyslot. Needs nothing its factor protects.
    fn seal(
        &mut self,
        aad: &[u8],
        sealing: &[u8; 32],
        master: &[u8; MASTER_LEN],
    ) -> Result<(), VaultError> {
        let sealed = hpke::seal_auth(
            sealing,
            &self.public,
            domains::VAULT_MASTER_SEAL,
            aad,
            master,
        )
        .map_err(hpke_failed)?;
        let (enc, ciphertext) = self.sealed.split_at_mut(hpke::ENC_LEN);
        enc.copy_from_slice(&sealed.enc);
        if ciphertext.len() != sealed.ciphertext.len() {
            return Err(VaultError::Aead("a seal of another length".into()));
        }
        ciphertext.copy_from_slice(&sealed.ciphertext);
        Ok(())
    }

    /// The master key, with the key the factor gives.
    fn open(&self, key: &[u8; 32], aad: &[u8]) -> Result<LockedBox<MASTER_LEN>, VaultError> {
        let (nonce, locked) = self.lock.split_at(NONCE_LEN);
        let inside =
            seal::open(key, aad, nonce, locked).map_err(|_| VaultError::WrongPassphrase)?;
        let (Some(private), Some(pinned)) = (
            inside.first_chunk::<32>(),
            inside.get(32..).and_then(|rest| rest.first_chunk::<32>()),
        ) else {
            return Err(VaultError::Damaged);
        };
        let (enc, ciphertext) = self.sealed.split_at(hpke::ENC_LEN);
        // The lock opened, so the factor is the right one. A seal it does not
        // accept was not made by this vault.
        let master = hpke::open_auth(
            private,
            pinned,
            domains::VAULT_MASTER_SEAL,
            aad,
            enc,
            ciphertext,
        )
        .map_err(|_| VaultError::Tampered)?;
        if master.len() != MASTER_LEN {
            return Err(VaultError::Damaged);
        }
        Ok(LockedBox::new_with(|buf| buf.copy_from_slice(&master)))
    }
}

/// The master key being replaced, sealed under the one that replaces it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Wrap([u8; WRAP_LEN]);

impl Wrap {
    fn seal(key: &[u8; 32], aad: &[u8], master: &[u8; MASTER_LEN]) -> Result<Self, VaultError> {
        let (nonce, sealed) = seal::seal(key, aad, master)?;
        let mut out = [0u8; WRAP_LEN];
        let (head, tail) = out.split_at_mut(NONCE_LEN);
        head.copy_from_slice(&nonce);
        tail.copy_from_slice(&sealed);
        Ok(Self(out))
    }

    fn open(&self, key: &[u8; 32], aad: &[u8]) -> Result<LockedBox<MASTER_LEN>, VaultError> {
        let (nonce, sealed) = self.0.split_at(NONCE_LEN);
        let master = seal::open(key, aad, nonce, sealed).map_err(|_| VaultError::Damaged)?;
        if master.len() != MASTER_LEN {
            return Err(VaultError::Damaged);
        }
        Ok(LockedBox::new_with(|buf| buf.copy_from_slice(&master)))
    }
}

/// An SSH key that opens the vault.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SshKeyslot {
    id: [u8; ID_LEN],
    slot: Keyslot,
}

/// A vault's factors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultHeader {
    pub stretch: Stretch,
    pub salt: [u8; 32],
    /// The salt of the duress derivation (random while unarmed).
    pub(crate) duress_salt: [u8; 32],
    /// `Argon2id(duress passphrase, duress_salt)[..32]`, or random bytes
    /// while unarmed.
    pub(crate) duress_tag: [u8; 32],
    /// One higher with every change.
    generation: u64,
    passphrase: Keyslot,
    keys: Vec<SshKeyslot>,
    /// The master key before this one, while data may still be under it.
    previous: Option<Wrap>,
    mac: [u8; 32],
}

/// A new vault's header and the two keys made with it.
pub(crate) struct Created {
    pub(crate) header: VaultHeader,
    pub(crate) master: LockedBox<32>,
    /// The sealing key: kept inside the vault, and what every later seal of a
    /// master key is made with.
    pub(crate) sealing: Zeroizing<[u8; 32]>,
}

impl VaultHeader {
    /// The header of a new vault, opened by `passphrase`. The one place that
    /// makes a sealing key.
    ///
    /// # Errors
    /// The KDF, the AEAD or HPKE failed.
    pub(crate) fn create(passphrase: &str) -> Result<Created, VaultError> {
        let master = new_master();
        let mut sealing = Zeroizing::new([0u8; 32]);
        rand::rngs::OsRng.fill_bytes(&mut *sealing);
        let mut salt = [0u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut salt);
        let stretch = Stretch::default();
        let key = passphrase_key(stretch, &salt, passphrase)?;
        let mut header = Self {
            stretch,
            salt,
            duress_salt: [0u8; 32],
            duress_tag: [0u8; 32],
            generation: 0,
            passphrase: Keyslot::new(&key, PASSPHRASE_AAD, &sealing, master.expose())?,
            keys: Vec::new(),
            previous: None,
            mac: [0u8; 32],
        };
        header.randomize_duress();
        header.reseal(&master);
        Ok(Created {
            header,
            master,
            sealing,
        })
    }

    /// Fill the duress pair with random bytes: the unarmed state.
    pub(crate) fn randomize_duress(&mut self) {
        rand::rngs::OsRng.fill_bytes(&mut self.duress_salt);
        rand::rngs::OsRng.fill_bytes(&mut self.duress_tag);
    }

    #[must_use]
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    /// The ids of the SSH keys that open the vault.
    pub fn key_ids(&self) -> impl Iterator<Item = &[u8; ID_LEN]> {
        self.keys.iter().map(|key| &key.id)
    }

    /// What an SSH key signs to open this vault. It begins with its label, so
    /// it can be nothing else a key is asked to sign.
    #[must_use]
    pub fn challenge(&self) -> Vec<u8> {
        let label = domains::VAULT_SSH_CHALLENGE;
        [label.as_bytes(), &blake3::derive_key(label, &self.salt)].concat()
    }

    /// The master key, by the passphrase.
    ///
    /// # Errors
    /// [`VaultError::WrongPassphrase`], or [`VaultError::Tampered`].
    pub(crate) fn open_with_passphrase(
        &self,
        passphrase: &str,
    ) -> Result<LockedBox<32>, VaultError> {
        let key = passphrase_key(self.stretch, &self.salt, passphrase)?;
        self.checked(self.passphrase.open(&key, PASSPHRASE_AAD)?)
    }

    /// The master key, by the signature the SSH key `id` gave the challenge.
    ///
    /// # Errors
    /// [`VaultError::NoSuchKey`], [`VaultError::WrongPassphrase`] for another
    /// signature, or [`VaultError::Tampered`].
    pub(crate) fn open_with_signature(
        &self,
        id: &[u8; ID_LEN],
        signature: &[u8],
    ) -> Result<LockedBox<32>, VaultError> {
        let key = self
            .keys
            .iter()
            .find(|key| key.id == *id)
            .ok_or(VaultError::NoSuchKey)?;
        self.checked(key.slot.open(&self.signature_key(signature), id)?)
    }

    /// Let the SSH key `id` open the vault too. Enrolled again, it replaces
    /// its own factor.
    ///
    /// # Errors
    /// [`VaultError::TooManyKeys`], or the AEAD or HPKE failed.
    pub(crate) fn add_key(
        &mut self,
        id: [u8; ID_LEN],
        signature: &[u8],
        master: &LockedBox<32>,
        sealing: &[u8; 32],
    ) -> Result<(), VaultError> {
        let slot = Keyslot::new(
            &self.signature_key(signature),
            &id,
            sealing,
            master.expose(),
        )?;
        self.keys.retain(|key| key.id != id);
        if self.keys.len() >= MAX_KEYS {
            return Err(VaultError::TooManyKeys);
        }
        self.keys.push(SshKeyslot { id, slot });
        self.reseal(master);
        Ok(())
    }

    /// The header that replaces this one when the SSH key `gone` is taken
    /// away, and its new master key.
    ///
    /// Every other factor receives the new master key; none of them is asked
    /// for anything. The header carries the old master key, sealed under the
    /// new one, until [`Self::settle`]: a change that was interrupted is
    /// finished with it. Written to disk, this header is the whole change
    /// committed, as the one metadata write that begins a LUKS2 re-encryption.
    ///
    /// # Errors
    /// [`VaultError::NoSuchKey`], [`VaultError::Unfinished`] while an earlier
    /// replacement has not settled, or the AEAD or HPKE failed.
    pub(crate) fn renewed(
        &self,
        gone: &[u8; ID_LEN],
        master: &LockedBox<32>,
        sealing: &[u8; 32],
    ) -> Result<(Self, LockedBox<32>), VaultError> {
        if self.previous.is_some() {
            return Err(VaultError::Unfinished);
        }
        let mut header = self.clone();
        header.keys.retain(|key| key.id != *gone);
        if header.keys.len() == self.keys.len() {
            return Err(VaultError::NoSuchKey);
        }
        let new = new_master();
        header
            .passphrase
            .seal(PASSPHRASE_AAD, sealing, new.expose())?;
        for key in &mut header.keys {
            key.slot.seal(&key.id, sealing, new.expose())?;
        }
        header.previous = Some(Wrap::seal(
            &previous_key(&new),
            PREVIOUS_AAD,
            master.expose(),
        )?);
        header.reseal(&new);
        Ok((header, new))
    }

    /// Whether the master key is being replaced.
    #[must_use]
    pub(crate) fn is_unfinished(&self) -> bool {
        self.previous.is_some()
    }

    /// The master key before this one, while data may still be under it.
    ///
    /// # Errors
    /// [`VaultError::Damaged`] when it does not open under `master`.
    pub(crate) fn previous(
        &self,
        master: &LockedBox<32>,
    ) -> Result<Option<LockedBox<32>>, VaultError> {
        self.previous
            .as_ref()
            .map(|wrap| wrap.open(&previous_key(master), PREVIOUS_AAD))
            .transpose()
    }

    /// Drop the master key before this one: no data is under it any more.
    pub(crate) fn settle(&mut self, master: &LockedBox<32>) {
        self.previous = None;
        self.reseal(master);
    }

    /// This header with the passphrase as the only factor: what an export
    /// carries, since a key is trusted on the device it was enrolled on.
    #[must_use]
    pub(crate) fn passphrase_only(mut self, master: &LockedBox<32>) -> Self {
        self.keys.clear();
        self.reseal(master);
        self
    }

    /// Authenticate the header after a change.
    pub(crate) fn reseal(&mut self, master: &LockedBox<32>) {
        self.generation += 1;
        self.mac = self.mac_under(master);
    }

    fn checked(&self, master: LockedBox<32>) -> Result<LockedBox<32>, VaultError> {
        // `blake3::Hash` compares in constant time.
        if blake3::Hash::from(self.mac) == blake3::Hash::from(self.mac_under(&master)) {
            Ok(master)
        } else {
            Err(VaultError::Tampered)
        }
    }

    fn mac_under(&self, master: &LockedBox<32>) -> [u8; 32] {
        let key = Zeroizing::new(blake3::derive_key(
            domains::VAULT_HEADER_MAC_KEY,
            master.expose(),
        ));
        blake3::keyed_hash(&key, &self.body()).into()
    }

    fn signature_key(&self, signature: &[u8]) -> Zeroizing<[u8; 32]> {
        let mut hasher = blake3::Hasher::new_derive_key(domains::VAULT_SSH_WRAP_KEY);
        hasher.update(&self.salt);
        hasher.update(signature);
        Zeroizing::new(hasher.finalize().into())
    }

    /// Everything the MAC covers.
    fn body(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(
            FIXED_LEN + self.keys.len() * (ID_LEN + KEYSLOT_LEN) + WRAP_LEN + TRAILER_LEN,
        );
        out.extend_from_slice(MAGIC);
        // `MAX_KEYS` fits a byte.
        let count = u8::try_from(self.keys.len()).unwrap_or(u8::MAX);
        let previous = u8::from(self.previous.is_some());
        out.extend_from_slice(&[HEADER_VERSION, count, previous, 0]);
        for number in [
            self.stretch.m_cost_kib,
            self.stretch.t_cost,
            self.stretch.p_cost,
            self.stretch.output_len,
        ] {
            out.extend_from_slice(&number.to_le_bytes());
        }
        out.extend_from_slice(&self.salt);
        out.extend_from_slice(&self.duress_salt);
        out.extend_from_slice(&self.duress_tag);
        out.extend_from_slice(&self.generation.to_le_bytes());
        write_keyslot(&mut out, &self.passphrase);
        for key in &self.keys {
            out.extend_from_slice(&key.id);
            write_keyslot(&mut out, &key.slot);
        }
        if let Some(previous) = &self.previous {
            out.extend_from_slice(&previous.0);
        }
        out
    }

    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = self.body();
        out.extend_from_slice(&self.mac);
        let checksum = blake3::hash(&out);
        out.extend_from_slice(checksum.as_bytes());
        out
    }

    /// Parse a header.
    ///
    /// # Errors
    /// [`VaultError::Schema`] when it is no header of this version, and
    /// [`VaultError::Damaged`] when it is one whose bytes changed.
    pub fn decode(bytes: &[u8]) -> Result<Self, VaultError> {
        if bytes.get(..4) != Some(MAGIC) || bytes.get(4) != Some(&HEADER_VERSION) {
            return Err(VaultError::Schema("not a Rekindle vault header".into()));
        }
        let (content, checksum) = bytes.split_last_chunk::<32>().ok_or(VaultError::Damaged)?;
        if blake3::hash(content) != blake3::Hash::from(*checksum) {
            return Err(VaultError::Damaged);
        }
        let mut fields = Fields(content.get(5..).ok_or(VaultError::Damaged)?);
        let [count, previous @ (0 | 1), 0] = fields.take()? else {
            return Err(VaultError::Damaged);
        };
        let header = Self {
            stretch: Stretch {
                m_cost_kib: u32::from_le_bytes(fields.take()?),
                t_cost: u32::from_le_bytes(fields.take()?),
                p_cost: u32::from_le_bytes(fields.take()?),
                output_len: u32::from_le_bytes(fields.take()?),
            },
            salt: fields.take()?,
            duress_salt: fields.take()?,
            duress_tag: fields.take()?,
            generation: u64::from_le_bytes(fields.take()?),
            passphrase: fields.keyslot()?,
            keys: (0..count)
                .map(|_| {
                    Ok(SshKeyslot {
                        id: fields.take()?,
                        slot: fields.keyslot()?,
                    })
                })
                .collect::<Result<_, VaultError>>()?,
            previous: match previous {
                0 => None,
                _ => Some(Wrap(fields.take()?)),
            },
            mac: fields.take()?,
        };
        if fields.0.is_empty() && header.keys.len() <= MAX_KEYS {
            Ok(header)
        } else {
            Err(VaultError::Damaged)
        }
    }
}

fn write_keyslot(out: &mut Vec<u8>, slot: &Keyslot) {
    out.extend_from_slice(&slot.lock);
    out.extend_from_slice(&slot.public);
    out.extend_from_slice(&slot.sealed);
}

/// What is left to read of a header.
struct Fields<'a>(&'a [u8]);

impl Fields<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N], VaultError> {
        let (field, rest) = self.0.split_first_chunk::<N>().ok_or(VaultError::Damaged)?;
        self.0 = rest;
        Ok(*field)
    }

    fn keyslot(&mut self) -> Result<Keyslot, VaultError> {
        Ok(Keyslot {
            lock: self.take()?,
            public: self.take()?,
            sealed: self.take()?,
        })
    }
}

const PASSPHRASE_AAD: &[u8] = b"passphrase";
const PREVIOUS_AAD: &[u8] = b"previous";

fn new_master() -> LockedBox<MASTER_LEN> {
    LockedBox::new_with(|buf| rand::rngs::OsRng.fill_bytes(buf))
}

/// What the master key before `master` is sealed under.
fn previous_key(master: &LockedBox<32>) -> Zeroizing<[u8; 32]> {
    Zeroizing::new(blake3::derive_key(
        domains::VAULT_PREVIOUS_WRAP_KEY,
        master.expose(),
    ))
}

fn passphrase_key(
    stretch: Stretch,
    salt: &[u8; 32],
    passphrase: &str,
) -> Result<Zeroizing<[u8; 32]>, VaultError> {
    let stretched = stretch.run(passphrase, salt)?;
    Ok(Zeroizing::new(blake3::derive_key(
        domains::VAULT_PASSPHRASE_WRAP_KEY,
        &stretched,
    )))
}

/// `{vault}.hdr`.
#[must_use]
pub fn header_path(vault_path: &Path) -> PathBuf {
    let mut p = vault_path.as_os_str().to_owned();
    p.push(".hdr");
    PathBuf::from(p)
}

/// Read a vault's header.
///
/// # Errors
/// [`VaultError::HeaderMissing`] when there is none; I/O or a malformed header.
pub fn read(vault_path: &Path) -> Result<VaultHeader, VaultError> {
    let path = header_path(vault_path);
    match std::fs::read(&path) {
        Ok(bytes) => VaultHeader::decode(&bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(VaultError::HeaderMissing),
        Err(e) => Err(e.into()),
    }
}

/// Write a new vault's header, owner-only. Refuses to replace one.
///
/// # Errors
/// [`VaultError::AlreadyExists`] or I/O.
pub(crate) fn write_new(vault_path: &Path, header: &VaultHeader) -> Result<(), VaultError> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let path = header_path(vault_path);
    let mut file = options.open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => VaultError::AlreadyExists,
        _ => e.into(),
    })?;
    file.write_all(&header.encode())?;
    file.sync_all()?;
    Ok(())
}

/// Replace an existing vault's header, whole or not at all.
///
/// # Errors
/// [`VaultError::HeaderMissing`] when there is none to replace; I/O.
pub(crate) fn rewrite(vault_path: &Path, header: &VaultHeader) -> Result<(), VaultError> {
    let path = header_path(vault_path);
    if !path.exists() {
        return Err(VaultError::HeaderMissing);
    }
    rekindle_utils::atomic_file::replace(&path, &header.encode())?;
    Ok(())
}

#[cfg(test)]
#[path = "header_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "header_kat_tests.rs"]
mod kat_tests;
