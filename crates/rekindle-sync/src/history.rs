//! Lightweight history range advertisements for presence sync.
//!
//! Each member advertises which message ranges they have cached locally
//! (the "Shared Locker" pattern from the Chiral Network model). Newcomers
//! or recovering peers can then target specific peers for message catchup
//! instead of blind-fetching from the DHT.

use rekindle_codec::member_record::history_ad::decode_history_ad;
use rekindle_codec::member_record::RecordScope;
use rekindle_codec::CodecError;
use rekindle_secrets::keys::MediaEncryptionKey;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryAd {
    pub channel_id: String,
    /// When the oldest message held was written, in wall milliseconds.
    pub oldest_ms: u64,
    /// When the newest was.
    pub newest_ms: u64,
}

impl HistoryAd {
    pub fn contains(&self, wall_ms: u64) -> bool {
        self.oldest_ms <= wall_ms && wall_ms <= self.newest_ms
    }
}

/// Select the best peer to request the messages written at `needed_ms` from.
///
/// Takes a slice of `(peer_index, &HistoryAd)` pairs. Returns the
/// `peer_index` of the peer whose advertised range covers that moment. If
/// multiple peers cover it, returns the one with the widest range (most
/// history). Returns `None` if no peer covers it.
pub fn select_best_peer(ads: &[(usize, &HistoryAd)], needed_ms: u64) -> Option<usize> {
    ads.iter()
        .filter(|(_, ad)| ad.contains(needed_ms))
        .max_by_key(|(_, ad)| ad.newest_ms - ad.oldest_ms)
        .map(|(idx, _)| *idx)
}

/// Select the peer offering the deepest backfill when the caller holds no
/// local history yet (no specific moment to target).
///
/// Returns the `peer_index` whose advertised range reaches furthest back —
/// the smallest `oldest_ms`, i.e. the most complete history. `None`
/// when there are no candidates.
#[must_use]
pub fn select_deepest_peer(ads: &[(usize, &HistoryAd)]) -> Option<usize> {
    ads.iter()
        .min_by_key(|(_, ad)| ad.oldest_ms)
        .map(|(idx, _)| *idx)
}

/// Decode a member's `M`/5 history ad (plan E3.2) into the ads peer
/// selection ranks. The codec verifies the pseudonym's signature for the
/// record `at` and opens the ranges with `key`, the current
/// `KeyScope::Community` key: a member without it reads no ads.
pub fn decode_member_history_ads(
    data: &[u8],
    key: &MediaEncryptionKey,
    at: RecordScope<'_>,
    pseudonym: &[u8; 32],
) -> Result<Vec<HistoryAd>, CodecError> {
    Ok(decode_history_ad(data, key, at, pseudonym)?
        .into_iter()
        .map(|range| HistoryAd {
            channel_id: hex::encode(range.channel_id.0),
            oldest_ms: range.oldest_ms,
            newest_ms: range.newest_ms,
        })
        .collect())
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
