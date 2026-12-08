//! Random identifier bytes, from one place.
//!
//! Two copies of this existed — `rekindle-channel`'s used
//! `rand::random()` and `src-tauri`'s used rand 0.8's `OsRng::fill_bytes`. Both are
//! cryptographically sound sources, which is exactly why the difference
//! went unnoticed: nothing was wrong, there were just two answers to one
//! question, and `check-duplicate-bodies` cannot see it because the
//! bodies genuinely differ.
//!
//! `SysRng` is the surviving one. It reads OS entropy directly rather
//! than through a userspace generator, so there is no reseeding policy
//! to reason about at a call site that only wants an identifier.

use rand::Rng;

/// Randomness as the engines read it for identifiers and keys (plan C9.2):
/// the production [`OsRandom`], or a seeded generator, so a seed fixes the
/// trace. Every implementation is a cryptographic generator (`CryptoRng`).
/// AEAD nonces never come from this seam: they stay on `SysRng` inside
/// `rekindle-secrets`.
pub trait RandomSource: rand::CryptoRng + Send + Sync {
    /// Fill `dest` with random bytes.
    fn fill(&self, dest: &mut [u8]);

    /// A random `u32`.
    fn next_u32(&self) -> u32 {
        let mut bytes = [0u8; 4];
        self.fill(&mut bytes);
        u32::from_le_bytes(bytes)
    }

    /// A uniform value in `[0, bound)`; `0` when `bound` is `0`. Rejection
    /// sampling, so no value is favoured.
    fn below(&self, bound: u64) -> u64 {
        if bound == 0 {
            return 0;
        }
        let zone = u64::MAX - (u64::MAX % bound);
        loop {
            let mut bytes = [0u8; 8];
            self.fill(&mut bytes);
            let value = u64::from_le_bytes(bytes);
            if value < zone {
                return value % bound;
            }
        }
    }
}

#[doc(hidden)]
pub use rand::rand_core;

/// Make a [`RandomSource`] a `rand::CryptoRng` through its `fill`: rand
/// 0.10 implements `CryptoRng` for every `TryCryptoRng` whose error is
/// `Infallible`, so the source implements `TryRng` and `TryCryptoRng`, and
/// every draw reads [`RandomSource::fill`].
#[macro_export]
macro_rules! crypto_rng_by_fill {
    ($source:ty) => {
        impl $crate::random::rand_core::TryRng for $source {
            type Error = ::core::convert::Infallible;

            fn try_next_u32(&mut self) -> ::core::result::Result<u32, Self::Error> {
                Ok($crate::random::RandomSource::next_u32(self))
            }

            fn try_next_u64(&mut self) -> ::core::result::Result<u64, Self::Error> {
                let mut bytes = [0u8; 8];
                $crate::random::RandomSource::fill(self, &mut bytes);
                Ok(u64::from_le_bytes(bytes))
            }

            fn try_fill_bytes(
                &mut self,
                dst: &mut [u8],
            ) -> ::core::result::Result<(), Self::Error> {
                $crate::random::RandomSource::fill(self, dst);
                Ok(())
            }
        }

        impl $crate::random::rand_core::TryCryptoRng for $source {}
    };
}

/// The operating system's entropy.
#[derive(Debug, Clone, Copy, Default)]
pub struct OsRandom;

crate::crypto_rng_by_fill!(OsRandom);

impl RandomSource for OsRandom {
    fn fill(&self, dest: &mut [u8]) {
        rand::rand_core::UnwrapErr(rand::rngs::SysRng).fill_bytes(dest);
    }
}

/// 16 random bytes from `rng`, for identifiers an engine mints.
#[must_use]
pub fn id_bytes_16_from(rng: &dyn RandomSource) -> [u8; 16] {
    let mut bytes = [0u8; 16];
    rng.fill(&mut bytes);
    bytes
}

/// 16 random bytes — the shape of a `ChannelId`, `CategoryId` or
/// `RoleId`.
#[must_use]
pub fn id_bytes_16() -> [u8; 16] {
    id_bytes_16_from(&OsRandom)
}

/// `len` random bytes, for nonces and salts.
#[must_use]
pub fn bytes(len: usize) -> Vec<u8> {
    let mut out = vec![0u8; len];
    rand::rand_core::UnwrapErr(rand::rngs::SysRng).fill_bytes(&mut out);
    out
}

#[cfg(test)]
#[path = "random_tests.rs"]
mod tests;
