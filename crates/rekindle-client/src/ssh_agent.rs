//! The user's SSH agent, asked to open an identity (draft-ietf-sshm-ssh-agent).
//!
//! The Host hands out a challenge, the agent signs it, and the signature is
//! the proof the Host opens the vault with. So the signature has to be the
//! same every time: Ed25519 (RFC 8032) and RSA with PKCS#1 v1.5 are, ECDSA is
//! not and is refused. RSA is always asked for SHA-512, since another hash
//! would be another proof.
//!
//! The agent is this process's own, so in a terminal reached over SSH with the
//! agent forwarded, it is the one of the machine the user sits at.

use std::time::Duration;

use rekindle_ipc::protocol::factor;
use rekindle_types::domains;
use rekindle_types::unlock::{EnrolledFactor, FactorId, Factors, SshKeyId, UnlockProof};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use zeroize::Zeroizing;

const FAILURE: u8 = 5;
const REQUEST_IDENTITIES: u8 = 11;
const IDENTITIES_ANSWER: u8 = 12;
const SIGN_REQUEST: u8 = 13;
const SIGN_RESPONSE: u8 = 14;
const RSA_SHA2_512: u32 = 4;

/// The largest answer read, and the most keys in one: far above what an agent
/// holds, so that a broken one cannot use up memory.
const MAX_ANSWER: usize = 1024 * 1024;
const MAX_IDENTITIES: usize = 1024;

/// How long the agent has to list its keys.
const LIST_DEADLINE: Duration = Duration::from_secs(3);
/// How long it has to sign: it may ask its user first.
const SIGN_DEADLINE: Duration = Duration::from_secs(60);

/// Why the agent did not open an identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AgentError {
    #[error("no SSH agent is running")]
    NotRunning,
    #[error("the SSH agent refused")]
    Refused,
    #[error("the SSH agent did not answer in time")]
    TimedOut,
    #[error("the SSH agent's answer was not valid")]
    Invalid,
    #[error("only Ed25519 and RSA keys can open an identity")]
    Unsupported,
}

/// A key the agent holds.
#[derive(Debug, Clone)]
pub struct AgentKey {
    /// As the agent listed it: a request to sign names the key so.
    blob: Vec<u8>,
    /// The key itself, also when the agent listed a certificate for it.
    key: ssh_key::PublicKey,
}

impl AgentKey {
    /// `None` for a key of a kind we do not know, which no identity can have
    /// enrolled.
    fn read(blob: &[u8], comment: &[u8]) -> Option<Self> {
        let key = ssh_key::PublicKey::from_bytes(blob)
            .map(|key| key.key_data().clone())
            .or_else(|_| {
                ssh_key::Certificate::from_bytes(blob)
                    .map(|certificate| certificate.public_key().clone())
            })
            .ok()?;
        Some(Self {
            blob: blob.to_vec(),
            key: ssh_key::PublicKey::new(key, String::from_utf8_lossy(comment).into_owned()),
        })
    }

    /// `SHA256:`, as `ssh-add -l` shows it.
    #[must_use]
    pub fn fingerprint(&self) -> String {
        self.key.fingerprint(ssh_key::HashAlg::Sha256).to_string()
    }

    #[must_use]
    pub fn comment(&self) -> String {
        self.key.comment().to_string()
    }

    /// The name this key has in the vault `challenge` is of. It differs from
    /// vault to vault.
    ///
    /// # Errors
    /// [`AgentError::Invalid`] for a key that cannot be written.
    pub fn id(&self, challenge: &[u8]) -> Result<SshKeyId, AgentError> {
        let bytes = self.key.to_bytes().map_err(|_| AgentError::Invalid)?;
        let mut hasher = blake3::Hasher::new_derive_key(domains::VAULT_SSH_KEY_ID);
        hasher.update(challenge);
        hasher.update(&bytes);
        Ok(hasher.finalize().into())
    }

    /// Whether it can open an identity: its signatures are the same each time.
    #[must_use]
    pub fn can_unlock(&self) -> bool {
        self.signs_with().is_ok()
    }

    /// The algorithm its signatures have, and the flags that ask for it.
    fn signs_with(&self) -> Result<(ssh_key::Algorithm, u32), AgentError> {
        match self.key.algorithm() {
            ssh_key::Algorithm::Ed25519 => Ok((ssh_key::Algorithm::Ed25519, 0)),
            ssh_key::Algorithm::Rsa { .. } => {
                let hash = Some(ssh_key::HashAlg::Sha512);
                Ok((ssh_key::Algorithm::Rsa { hash }, RSA_SHA2_512))
            }
            _ => Err(AgentError::Unsupported),
        }
    }
}

trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<S: AsyncRead + AsyncWrite + Unpin + Send> Stream for S {}

/// A connection to the user's agent.
pub struct SshAgent(Box<dyn Stream>);

impl SshAgent {
    /// Connect to the agent `SSH_AUTH_SOCK` names, or on Windows to
    /// OpenSSH's.
    ///
    /// # Errors
    /// [`AgentError::NotRunning`].
    pub async fn connect() -> Result<Self, AgentError> {
        let named = std::env::var_os("SSH_AUTH_SOCK").filter(|path| !path.is_empty());
        #[cfg(windows)]
        let named = named.or_else(|| Some(r"\\.\pipe\openssh-ssh-agent".into()));
        let path = named.ok_or(AgentError::NotRunning)?;
        Self::at(std::path::Path::new(&path)).await
    }

    /// Connect to the agent at `path`.
    ///
    /// # Errors
    /// [`AgentError::NotRunning`].
    pub async fn at(path: &std::path::Path) -> Result<Self, AgentError> {
        #[cfg(unix)]
        let stream = tokio::net::UnixStream::connect(path).await;
        #[cfg(windows)]
        let stream = tokio::net::windows::named_pipe::ClientOptions::new().open(path);
        stream
            .map(|stream| Self(Box::new(stream)))
            .map_err(|_| AgentError::NotRunning)
    }

    /// The keys the agent holds.
    ///
    /// # Errors
    /// It refused, was too slow, or answered nonsense.
    pub async fn keys(&mut self) -> Result<Vec<AgentKey>, AgentError> {
        let answer = self.ask(REQUEST_IDENTITIES, &[], LIST_DEADLINE).await?;
        let mut left = answered(&answer, IDENTITIES_ANSWER)?;
        let count = take_number(&mut left)?;
        if count > MAX_IDENTITIES {
            return Err(AgentError::Invalid);
        }
        let mut keys = Vec::new();
        for _ in 0..count {
            let (blob, comment) = (take(&mut left)?, take(&mut left)?);
            keys.extend(AgentKey::read(blob, comment));
        }
        if left.is_empty() {
            Ok(keys)
        } else {
            Err(AgentError::Invalid)
        }
    }

    /// `key`'s signature of `challenge`, checked against the key.
    ///
    /// # Errors
    /// The key is of a kind whose signatures differ each time, or the agent
    /// refused, was too slow, or answered with another signature.
    pub async fn sign(
        &mut self,
        key: &AgentKey,
        challenge: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, AgentError> {
        let (algorithm, flags) = key.signs_with()?;
        let mut body = Vec::new();
        put(&mut body, &key.blob)?;
        put(&mut body, challenge)?;
        body.extend_from_slice(&flags.to_be_bytes());
        let answer = self.ask(SIGN_REQUEST, &body, SIGN_DEADLINE).await?;
        let mut left = answered(&answer, SIGN_RESPONSE)?;
        let signature =
            ssh_key::Signature::try_from(take(&mut left)?).map_err(|_| AgentError::Invalid)?;
        let ours = signature::Verifier::verify(key.key.key_data(), challenge, &signature).is_ok();
        if ours && left.is_empty() && signature.algorithm() == algorithm {
            Ok(Zeroizing::new(signature.as_bytes().to_vec()))
        } else {
            Err(AgentError::Invalid)
        }
    }

    /// The proof that opens the identity `factors` are of, by the first key
    /// the agent holds that is enrolled; `None` when it holds none.
    ///
    /// # Errors
    /// As [`Self::sign`].
    pub async fn prove(&mut self, factors: &Factors) -> Result<Option<UnlockProof>, AgentError> {
        // An agent is not even asked for its keys unless one could be of use.
        if !any_enrolled(factors) {
            return Ok(None);
        }
        for key in self.keys().await? {
            let id = FactorId::SshKey(key.id(&factors.challenge)?);
            if factors.enrolled.contains(&id) {
                let secret = self.sign(&key, &factors.challenge).await?;
                return Ok(Some(UnlockProof::Factor { id, secret }));
            }
        }
        Ok(None)
    }

    /// The request that enrols `key` for the identity `factors` are of.
    ///
    /// # Errors
    /// As [`Self::sign`], and [`AgentError::Unsupported`] when the agent does
    /// not answer the same twice: such a key would never open anything again.
    pub async fn enrol(
        &mut self,
        key: &AgentKey,
        factors: &Factors,
    ) -> Result<factor::Enrol, AgentError> {
        let secret = self.sign(key, &factors.challenge).await?;
        if self.sign(key, &factors.challenge).await? != secret {
            return Err(AgentError::Unsupported);
        }
        let public_key = key.key.to_openssh().map_err(|_| AgentError::Invalid)?;
        Ok(factor::Enrol {
            factor: EnrolledFactor::SshKey {
                id: key.id(&factors.challenge)?,
                public_key,
            },
            secret,
        })
    }

    /// Send one message and read its answer: `length ‖ kind ‖ body`.
    async fn ask(
        &mut self,
        kind: u8,
        body: &[u8],
        deadline: Duration,
    ) -> Result<Zeroizing<Vec<u8>>, AgentError> {
        let mut message = vec![kind];
        message.extend_from_slice(body);
        let mut framed = Vec::new();
        put(&mut framed, &message)?;
        let stream = &mut self.0;
        let exchange = async move {
            stream.write_all(&framed).await?;
            stream.flush().await?;
            let length = usize::try_from(stream.read_u32().await?).unwrap_or(usize::MAX);
            if length == 0 || length > MAX_ANSWER {
                return Err(std::io::ErrorKind::InvalidData.into());
            }
            let mut answer = Zeroizing::new(vec![0; length]);
            stream.read_exact(&mut answer).await?;
            Ok::<_, std::io::Error>(answer)
        };
        match tokio::time::timeout(deadline, exchange).await {
            Ok(answer) => answer.map_err(|_| AgentError::Invalid),
            Err(_) => Err(AgentError::TimedOut),
        }
    }
}

/// The proof by which the user's agent opens the identity `factors` are of;
/// `None` when it cannot: no key is enrolled, the agent holds none of them, or
/// there is no agent.
///
/// # Errors
/// The agent has a key that would open it and did not sign.
pub(crate) async fn proof(factors: &Factors) -> Result<Option<UnlockProof>, AgentError> {
    if !any_enrolled(factors) {
        return Ok(None);
    }
    match SshAgent::connect().await {
        Ok(mut agent) => agent.prove(factors).await,
        Err(_) => Ok(None),
    }
}

fn any_enrolled(factors: &Factors) -> bool {
    factors.enrolled.iter().any(|id| match id {
        FactorId::SshKey(_) => true,
        FactorId::Keyring => false,
    })
}

/// An SSH key that opens the unlocked identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnrolledKey {
    pub id: SshKeyId,
    /// `SHA256:`, as `ssh-add -l` shows it.
    pub fingerprint: String,
    pub comment: String,
    /// In OpenSSH's own form: algorithm, key, comment.
    pub public_key: String,
}

/// The SSH keys among the `enrolled` factors.
///
/// # Errors
/// [`AgentError::Invalid`] for one that is no public key.
pub fn enrolled_keys(enrolled: Vec<EnrolledFactor>) -> Result<Vec<EnrolledKey>, AgentError> {
    enrolled
        .into_iter()
        .filter_map(|factor| match factor {
            EnrolledFactor::SshKey { id, public_key } => Some((id, public_key)),
            EnrolledFactor::Keyring => None,
        })
        .map(|(id, public_key)| {
            let key =
                ssh_key::PublicKey::from_openssh(&public_key).map_err(|_| AgentError::Invalid)?;
            Ok(EnrolledKey {
                id,
                fingerprint: key.fingerprint(ssh_key::HashAlg::Sha256).to_string(),
                comment: key.comment().to_string(),
                public_key,
            })
        })
        .collect()
}

/// The body of `answer` when it is of `kind`.
fn answered(answer: &[u8], kind: u8) -> Result<&[u8], AgentError> {
    match answer.split_first() {
        Some((got, body)) if *got == kind => Ok(body),
        Some((&FAILURE, _)) => Err(AgentError::Refused),
        _ => Err(AgentError::Invalid),
    }
}

fn take_number(left: &mut &[u8]) -> Result<usize, AgentError> {
    let (number, rest) = left.split_first_chunk::<4>().ok_or(AgentError::Invalid)?;
    *left = rest;
    usize::try_from(u32::from_be_bytes(*number)).map_err(|_| AgentError::Invalid)
}

/// The next string: its length, then its bytes (RFC 4251 §5).
fn take<'a>(left: &mut &'a [u8]) -> Result<&'a [u8], AgentError> {
    let length = take_number(left)?;
    let (value, rest) = left.split_at_checked(length).ok_or(AgentError::Invalid)?;
    *left = rest;
    Ok(value)
}

fn put(out: &mut Vec<u8>, value: &[u8]) -> Result<(), AgentError> {
    let length = u32::try_from(value.len()).map_err(|_| AgentError::Invalid)?;
    out.extend_from_slice(&length.to_be_bytes());
    out.extend_from_slice(value);
    Ok(())
}
