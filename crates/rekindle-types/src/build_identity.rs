//! Recognizable source identity carried alongside the protocol compatibility identifier.

use serde::{Deserialize, Serialize};

/// Build provenance is diagnostic; only `protocol` determines frame compatibility.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildIdentity {
    pub protocol: String,
    pub version: String,
    pub commit: String,
    /// Source commit time, ISO 8601 to the second; not the compilation time.
    pub committed: String,
    pub state: String,
    pub release: String,
}

impl BuildIdentity {
    /// Handshake metadata is bounded printable ASCII, never terminal control text.
    #[must_use]
    pub fn decode(payload: &[u8]) -> Option<Self> {
        if payload.len() > 2048 {
            return None;
        }
        let identity: Self = serde_json::from_slice(payload).ok()?;
        let fields = [
            &identity.protocol,
            &identity.version,
            &identity.commit,
            &identity.committed,
            &identity.state,
            &identity.release,
        ];
        fields
            .iter()
            .all(|field| {
                !field.is_empty()
                    && field.len() <= 256
                    && field.chars().all(|c| c.is_ascii_graphic())
            })
            .then_some(identity)
    }

    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("string-only build identity serializes")
    }
}

impl std::fmt::Display for BuildIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} release={} commit={} committed={} {} protocol={}",
            self.version, self.release, self.commit, self.committed, self.state, self.protocol
        )
    }
}

/// An old peer's bare protocol ID is evidence, but supplies no source provenance.
#[must_use]
pub fn describe(payload: &[u8]) -> String {
    if let Some(identity) = BuildIdentity::decode(payload) {
        return identity.to_string();
    }
    if payload.len() == 16 && payload.iter().all(u8::is_ascii_hexdigit) {
        return format!(
            "protocol={} (release, commit, timestamp and source state unavailable)",
            String::from_utf8_lossy(payload)
        );
    }
    "invalid build identity (metadata unavailable)".to_owned()
}

#[cfg(test)]
#[path = "build_identity_tests.rs"]
mod tests;
