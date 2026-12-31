//! Initial member-record publication shared by origin and join.

use std::future::Future;

use rekindle_records::lease::LeaseId;
use rekindle_records::port::{OpenIntent, RecordPort};
use rekindle_types::dht_layout::member_record;
use rekindle_types::presence::SessionStatus;

use super::{
    encode_beat, first_beat, own_card, read_written_subkey, OwnCardText, OwnProfile, OwnRecord,
};

/// Publish the initial record in §4.4 order, on a lease already owned by
/// the caller. The caller bounds the wait and releases the lease.
pub(crate) async fn publish_initial_record<F>(
    port: &dyn RecordPort,
    lease: LeaseId,
    own: &OwnRecord<'_>,
    profile: &OwnProfile,
    hpke_secret: &[u8; 32],
    publish_ops: F,
) -> Result<(), String>
where
    F: Future<Output = Result<(), String>>,
{
    let text = OwnCardText {
        display_name: profile.display_name.clone(),
        ..OwnCardText::default()
    };
    let card = own_card(&text, hpke_secret)
        .encode(own.scope(), own.pseudonym)
        .map_err(|e| format!("member card: {e}"))?;
    set(port, lease, member_record::CARD, card, true).await?;
    if !profile.route.is_empty() {
        let routes = crate::member_routes::encode_routes(own, &profile.route, profile.now_ms)
            .map_err(|e| e.to_string())?;
        set(port, lease, member_record::ROUTES, routes, true).await?;
    }
    publish_ops.await?;
    if profile.status != SessionStatus::Invisible {
        let beat = encode_beat(own, &first_beat(profile))?;
        set(port, lease, member_record::BEAT, beat, false).await?;
    }
    Ok(())
}

async fn set(
    port: &dyn RecordPort,
    lease: LeaseId,
    subkey: u32,
    bytes: Vec<u8>,
    republish: bool,
) -> Result<(), String> {
    port.set_and_wait(lease, subkey, bytes.clone(), None, republish)
        .await
        .and_then(|outcome| outcome.require_stored(subkey))
        .map_err(|e| format!("write member record subkey {subkey}: {e}"))?;
    read_written_subkey(port, lease, subkey, &bytes)
        .await
        .map(drop)
        .map_err(|e| e.to_string())
}

/// Publish a joiner's card, routes, ops and (if visible) first beat.
/// The card makes the record openable before the op names it.
///
/// # Errors
/// A step failed or publication ran out of the network command budget.
pub async fn publish_own_record<F>(
    port: &dyn RecordPort,
    own: &OwnRecord<'_>,
    profile: &OwnProfile,
    hpke_secret: &[u8; 32],
    publish_ops: F,
    deadline: tokio::time::Instant,
) -> Result<(), String>
where
    F: Future<Output = Result<(), String>>,
{
    let lease = tokio::time::timeout_at(
        deadline,
        port.acquire(own.record, Some(own.writer), OpenIntent::Hold),
    )
    .await
    .map_err(|_| "opening the member record timed out")?
    .map_err(|e| format!("open member record: {e}"))?;
    let published = tokio::time::timeout_at(
        deadline,
        publish_initial_record(port, lease, own, profile, hpke_secret, publish_ops),
    )
    .await;
    port.release(lease).await;
    published.map_err(|_| "publishing the member record timed out".to_owned())?
}
