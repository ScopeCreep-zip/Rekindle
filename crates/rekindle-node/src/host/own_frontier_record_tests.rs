//! Our frontier republish (`republish_own_frontier`, `M`/3) is written on
//! our device's op record with its owner (ADR 0022 rule 3, plan E3.2 K5i):
//! `M(p,d)` with `K_M(p,d)` for a second device, never the person's `M(p)`
//! with `K_M(p)`; the first device's stays `M(p)` with `K_M(p)`.

use std::sync::Arc;
use std::time::Duration;

use rekindle_events::EventStream;
use rekindle_governance::device_writer::{endorse, retire, DeviceRecord};
use rekindle_governance::merge;
use rekindle_governance::state::GovernanceState;
use rekindle_governance_runtime::deps::GovernanceRuntimeDeps as _;
use rekindle_governance_runtime::device_signer::first_endorsement;
use rekindle_governance_runtime::unlock_barrier::BarrierPhase;
use rekindle_governance_runtime::GovernanceRuntimeError;
use rekindle_ipc::protocol::{
    community::lifecycle, CommunityRequest, IpcRequest, IpcResponse, LifecycleRequest,
};
use rekindle_ipc::{Caller, ConnId, HostApi};
use rekindle_secrets::derive;
use rekindle_secrets::ed25519_dalek::SigningKey;
use rekindle_types::dto::community::{CommunityView, DeviceStatus};
use rekindle_types::dto::community_capability::{DeviceReEnrolControl, DEVICE_RE_ENROL_HELD};
use rekindle_types::governance::{GenesisCert, GovernanceEntry, GovernanceOp};
use rekindle_types::id::PseudonymKey;
use rekindle_types::intent::IntentProof;
use rekindle_types::subscription_events::{GovernanceEvent, StreamFrame, SubscriptionEvent};
use rekindle_vault::typed::device_keys::store_device_op_key;

use super::{create_ann, offline_host, seed_registry_community, Host};
use crate::host::adapters::governance::HostGovernance;
use crate::host::community::CommunityState;

const FRONTIER_COMMUNITY: &str = "c1";
const PERSON_SECRET: [u8; 32] = [9; 32];
const PERSON_RECORD: &str = "VLD0:mp";
const PERSON_OWNER: &str = "K_M(p)";
const PHONE_RECORD: &str = "VLD0:mpd";
const PHONE_OWNER: &str = "K_M(p,d)";
const LAPTOP_KEY: [u8; 32] = [8; 32];
const PHONE_KEY: [u8; 32] = [7; 32];

/// The person's cert (its first device `LAPTOP_KEY` bound to `M(p)`) and a
/// state that also endorses its second device `PHONE_KEY` for `M(p,d)`.
fn two_device_state() -> (PseudonymKey, GenesisCert, GovernanceState) {
    let p = derive::derive_community_pseudonym(&PERSON_SECRET, FRONTIER_COMMUNITY);
    let author = PseudonymKey(p.verifying_key().to_bytes());
    let laptop = SigningKey::from_bytes(&LAPTOP_KEY);
    let creator_device = first_endorsement(&p, FRONTIER_COMMUNITY, &laptop, PERSON_RECORD, "o");
    let cert = GenesisCert {
        name: "c".into(),
        policy: rekindle_types::governance::AdmissionMode::Open,
        initial_roles: Vec::new(),
        creator_pseudonym: author.clone(),
        creator_member_record: PERSON_RECORD.into(),
        creator_member_record_owner: "o".into(),
        created_at: 1,
        additional_creators: Vec::new(),
        predecessor: None,
        creator_device: Some(creator_device),
    };
    let mut state = merge::merge(&cert, &[]);
    state.devices.seed_genesis(FRONTIER_COMMUNITY, &cert);
    let phone = SigningKey::from_bytes(&PHONE_KEY)
        .verifying_key()
        .to_bytes();
    let record = DeviceRecord {
        record: PHONE_RECORD.into(),
        owner: "opd".into(),
    };
    let held = state.devices.member(&author);
    let e = endorse(
        &p,
        FRONTIER_COMMUNITY,
        PERSON_RECORD,
        held,
        phone,
        record,
        [0; 32],
    )
    .expect("endorse phone");
    state.devices.absorb(
        FRONTIER_COMMUNITY,
        &GovernanceOp {
            author: author.clone(),
            seq: 0,
            prev: None,
            deps: Vec::new(),
            issued_at: 0,
            body: GovernanceEntry::DeviceKey(e),
            sig: [0; 64],
            device_key: phone,
        },
    );
    (author, cert, state)
}

/// The record and owner our frontier republish writes with, on a device
/// holding `device_key` (bound to `M(p,d)` when `phone`).
async fn frontier_target(device_key: [u8; 32], phone: bool) -> (String, String) {
    let dir = tempfile::tempdir().unwrap();
    let host = offline_host(&dir).await;
    let owner = create_ann(&host).await.public_key;
    seed_registry_community(&host, &owner).await;
    let (me, cert, state) = two_device_state();
    if let Some(c1) = host
        .ctx
        .communities
        .map()
        .write()
        .get_mut(FRONTIER_COMMUNITY)
    {
        c1.my_pseudonym_key = Some(me.to_hex());
        c1.genesis_cert = Some(cert);
    }
    host.ctx
        .communities
        .set_my_member_record(FRONTIER_COMMUNITY, PERSON_RECORD);
    {
        let guard = host.ctx.vault.lock();
        let vault = guard.as_ref().expect("identity vault");
        let key = rekindle_vault::VaultKey::MemberRecordOwner {
            community: FRONTIER_COMMUNITY.into(),
        };
        vault.put(&key, PERSON_OWNER.as_bytes()).unwrap();
    }
    {
        let guard = host.ctx.device_vault.lock();
        let vault = guard.as_ref().expect("device vault");
        rekindle_vault::typed::device_keys::store_device_op_key(
            vault,
            FRONTIER_COMMUNITY,
            &device_key,
        )
        .unwrap();
        if phone {
            rekindle_vault::typed::device_keys::store_device_record(
                vault,
                FRONTIER_COMMUNITY,
                PHONE_RECORD,
                PHONE_OWNER,
            )
            .unwrap();
        }
    }
    let governance = HostGovernance::new(Arc::clone(&host.ctx));
    governance.set_governance_state(FRONTIER_COMMUNITY, state);
    let (record, writer) = governance.own_op_record_writer(FRONTIER_COMMUNITY).unwrap();
    let target = (record, writer.as_str().to_owned());
    host.shutdown().await.unwrap();
    target
}

#[tokio::test]
async fn a_second_devices_frontier_lands_on_its_own_record_with_its_own_owner() {
    assert_eq!(
        frontier_target(PHONE_KEY, true).await,
        (PHONE_RECORD.to_owned(), PHONE_OWNER.to_owned()),
        "a second device republishes on M(p,d) with K_M(p,d), never on M(p)"
    );
}

#[tokio::test]
async fn the_first_devices_frontier_stays_on_the_member_record() {
    assert_eq!(
        frontier_target(LAPTOP_KEY, false).await,
        (PERSON_RECORD.to_owned(), PERSON_OWNER.to_owned()),
    );
}

/// A re-join from the phone (bound to `M(p,d)` by an earlier membership's
/// `DeviceKey`): signing its `MemberJoined` makes it the member's first
/// device (ADR 0022 rule 3), so its device vault entry keeps the key and
/// binds no record; its op record is the new `M(p)`, owned by `K_M(p)`,
/// never the stale `M(p,d)`.
#[tokio::test]
async fn a_rejoin_clears_the_phones_stale_device_record() {
    use rekindle_vault::typed::device_keys::{
        load_device_record, store_device_op_key, store_device_record,
    };
    let dir = tempfile::tempdir().unwrap();
    let host = offline_host(&dir).await;
    create_ann(&host).await;
    {
        let guard = host.ctx.device_vault.lock();
        let vault = guard.as_ref().expect("device vault");
        store_device_op_key(vault, FRONTIER_COMMUNITY, &PHONE_KEY).unwrap();
        store_device_record(vault, FRONTIER_COMMUNITY, PHONE_RECORD, PHONE_OWNER).unwrap();
    }
    let governance = HostGovernance::new(Arc::clone(&host.ctx));
    let later = rekindle_governance_runtime::device_signer::device_op_key(
        &governance,
        FRONTIER_COMMUNITY,
        false,
    )
    .unwrap();
    assert_eq!(later.to_bytes(), PHONE_KEY, "a later op keeps the key");
    {
        let guard = host.ctx.device_vault.lock();
        let vault = guard.as_ref().expect("device vault");
        assert!(
            load_device_record(vault, FRONTIER_COMMUNITY)
                .unwrap()
                .is_some(),
            "a later op leaves the binding"
        );
    }
    let joined = rekindle_governance_runtime::device_signer::device_op_key(
        &governance,
        FRONTIER_COMMUNITY,
        true,
    )
    .unwrap();
    assert_eq!(joined.to_bytes(), PHONE_KEY, "the re-join keeps the key");
    {
        let guard = host.ctx.device_vault.lock();
        let vault = guard.as_ref().expect("device vault");
        assert!(
            load_device_record(vault, FRONTIER_COMMUNITY)
                .unwrap()
                .is_none(),
            "the re-join's MemberJoined binds M(p): no M(p,d) is left"
        );
    }
    host.shutdown().await.unwrap();
}

/// The unlock catch-up's device check (ADR 0022 rule 4, lead decision 63,
/// plan K5k): a held key bound to `M(p,d)` whose endorsement binds no
/// current member record drops the binding, reads `NeedsReenrol` and
/// writes nothing (`DeviceUnendorsed`); an endorsed key keeps its binding.
async fn device_check(device_key: [u8; 32]) -> (bool, DeviceStatus, Result<(), String>) {
    let dir = tempfile::tempdir().unwrap();
    let host = offline_host(&dir).await;
    let owner = create_ann(&host).await.public_key;
    seed_registry_community(&host, &owner).await;
    let (me, cert, state) = two_device_state();
    if let Some(c1) = host
        .ctx
        .communities
        .map()
        .write()
        .get_mut(FRONTIER_COMMUNITY)
    {
        c1.my_pseudonym_key = Some(me.to_hex());
        c1.genesis_cert = Some(cert);
    }
    (host.ctx.communities).set_my_member_record(FRONTIER_COMMUNITY, PERSON_RECORD);
    let bound = |host: &crate::host::Host| {
        let guard = host.ctx.device_vault.lock();
        let vault = guard.as_ref().expect("device vault");
        rekindle_vault::typed::device_keys::load_device_record(vault, FRONTIER_COMMUNITY)
            .unwrap()
            .is_some()
    };
    {
        let guard = host.ctx.device_vault.lock();
        let vault = guard.as_ref().expect("device vault");
        use rekindle_vault::typed::device_keys::{store_device_op_key, store_device_record};
        store_device_op_key(vault, FRONTIER_COMMUNITY, &device_key).unwrap();
        store_device_record(vault, FRONTIER_COMMUNITY, PHONE_RECORD, PHONE_OWNER).unwrap();
    }
    let governance = HostGovernance::new(Arc::clone(&host.ctx));
    governance.set_governance_state(FRONTIER_COMMUNITY, state);
    governance.catch_up_own_device(FRONTIER_COMMUNITY);
    let kept = bound(&host);
    let status = governance.device_status(FRONTIER_COMMUNITY);
    let written = governance
        .own_op_record_writer(FRONTIER_COMMUNITY)
        .map(|_| ());
    host.shutdown().await.unwrap();
    (kept, status, written)
}

#[tokio::test]
async fn an_unendorsed_device_drops_its_binding_and_needs_reenrol() {
    let (kept, status, written) = device_check([6; 32]).await;
    assert!(!kept, "the stale M(p,d) binding is dropped");
    assert_eq!(status, DeviceStatus::NeedsReenrol);
    assert!(written.unwrap_err().contains("is not endorsed"));
}

#[tokio::test]
async fn an_endorsed_device_keeps_its_binding() {
    let (kept, status, written) = device_check(PHONE_KEY).await;
    assert!(kept);
    assert_eq!(status, DeviceStatus::Enrolled);
    assert!(written.is_ok());
}

async fn device_re_enrol_view(host: &Host) -> CommunityView {
    let response = host
        .call(
            Caller::shell(),
            IpcRequest::Community(CommunityRequest::Lifecycle(
                LifecycleRequest::CommunityViews(lifecycle::CommunityViews),
            )),
        )
        .await;
    let IpcResponse::Ok { data, .. } = response else {
        panic!("community views: {response:?}");
    };
    serde_json::from_value::<Vec<CommunityView>>(data)
        .unwrap()
        .into_iter()
        .find(|view| view.id == FRONTIER_COMMUNITY)
        .unwrap()
}

async fn next_re_enrol_control(
    events: &mut EventStream,
    expected_community: &str,
    expected_reason: Option<&str>,
) -> DeviceReEnrolControl {
    tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(frame) = events.next().await {
            let StreamFrame::Event(event) = frame else {
                continue;
            };
            let SubscriptionEvent::Governance(GovernanceEvent::CatchUp {
                community,
                device_re_enrol,
                ..
            }) = event.event
            else {
                continue;
            };
            if community == expected_community
                && device_re_enrol.disabled_reason.as_deref() == expected_reason
            {
                return device_re_enrol;
            }
        }
        panic!("event stream ended before the re-enrol control arrived");
    })
    .await
    .expect("live re-enrol control")
}

async fn seed_retired_device(host: &Host) -> HostGovernance {
    let owner = create_ann(host).await.public_key;
    seed_registry_community(host, &owner).await;
    let (me, cert, mut state) = two_device_state();
    let person = derive::derive_community_pseudonym(&PERSON_SECRET, FRONTIER_COMMUNITY);
    let laptop = SigningKey::from_bytes(&LAPTOP_KEY)
        .verifying_key()
        .to_bytes();
    let retired = retire(
        &person,
        FRONTIER_COMMUNITY,
        PERSON_RECORD,
        state.devices.member(&me).unwrap(),
        laptop,
        0,
    )
    .unwrap();
    state.devices.absorb(
        FRONTIER_COMMUNITY,
        &GovernanceOp {
            author: me.clone(),
            seq: 1,
            prev: None,
            deps: Vec::new(),
            issued_at: 0,
            body: GovernanceEntry::DeviceRetired(retired),
            sig: [0; 64],
            device_key: SigningKey::from_bytes(&PHONE_KEY)
                .verifying_key()
                .to_bytes(),
        },
    );
    {
        let mut communities = host.ctx.communities.map().write();
        let community = communities.get_mut(FRONTIER_COMMUNITY).unwrap();
        community.my_pseudonym_key = Some(me.to_hex());
        community.genesis_cert = Some(cert);
        // A window elsewhere on this same device also gets the hold reason.
        communities.insert("c2".into(), CommunityState::new("c2"));
    }
    host.ctx
        .communities
        .set_my_member_record(FRONTIER_COMMUNITY, PERSON_RECORD);
    store_device_op_key(
        host.ctx.device_vault.lock().as_ref().unwrap(),
        FRONTIER_COMMUNITY,
        &LAPTOP_KEY,
    )
    .unwrap();
    let governance = HostGovernance::new(Arc::clone(&host.ctx));
    governance.set_governance_state(FRONTIER_COMMUNITY, state);
    governance
}

#[tokio::test]
async fn a_held_device_re_enrol_disables_the_control_and_refuses_a_second_commit() {
    let dir = tempfile::tempdir().unwrap();
    let host = offline_host(&dir).await;
    let governance = seed_retired_device(&host).await;
    let before = device_re_enrol_view(&host).await;
    assert_eq!(before.device_status, DeviceStatus::NeedsReenrol);
    assert_eq!(before.device_re_enrol.disabled_reason, None);
    assert_eq!(
        before.device_re_enrol.posting_disabled_reason.as_deref(),
        Some("Re-enrol this device to post here.")
    );
    let notice = |control: &DeviceReEnrolControl| {
        serde_json::to_value(control)
            .unwrap()
            .get("notice")
            .cloned()
    };
    assert_eq!(
        notice(&before.device_re_enrol),
        Some(serde_json::json!({
            "text": "This device can't post here until it is enrolled again.",
            "tone": "danger",
            "actionAvailable": true,
        }))
    );

    let shell = Caller::shell();
    let stale_caller = Caller {
        conn: ConnId::Bus(7),
        ..Caller::shell()
    };
    let re_enrol = IpcRequest::Community(CommunityRequest::Lifecycle(
        LifecycleRequest::CommunityDeviceReEnrol(lifecycle::CommunityDeviceReEnrol),
    ));
    let selection = host.call(shell.clone(), re_enrol.clone()).await;
    let IpcResponse::IntentRequired(first) = selection else {
        panic!("first review: {selection:?}");
    };
    let selection = host.call(stale_caller.clone(), re_enrol).await;
    let IpcResponse::IntentRequired(second) = selection else {
        panic!("second review: {selection:?}");
    };
    let commit = |intent_id| IpcRequest::IntentCommit {
        intent_id,
        proof: IntentProof::Acknowledged,
    };
    let mut events = host.subscribe(None).await.unwrap();
    let response = host.call(shell, commit(first.intent_id)).await;
    let IpcResponse::Ok { data, .. } = response else {
        panic!("first commit: {response:?}");
    };
    assert_eq!(data["reEnrolled"][0]["heldOpId"], "device-re-enrol");
    let held = device_re_enrol_view(&host).await;
    assert_eq!(
        held.catch_up.unwrap().pending[0].label,
        "Re-enrolling this device"
    );
    assert_eq!(
        held.device_re_enrol.disabled_reason.as_deref(),
        Some(DEVICE_RE_ENROL_HELD)
    );
    assert_eq!(
        notice(&held.device_re_enrol),
        Some(serde_json::json!({
            "text": DEVICE_RE_ENROL_HELD,
            "tone": "normal",
            "actionAvailable": false,
        }))
    );
    assert_eq!(
        held.device_re_enrol.posting_disabled_reason.as_deref(),
        Some("You can post here once the waiting re-enrolment catches up.")
    );
    let held_update =
        next_re_enrol_control(&mut events, FRONTIER_COMMUNITY, Some(DEVICE_RE_ENROL_HELD)).await;
    assert_eq!(held_update, held.device_re_enrol);
    let other_held = next_re_enrol_control(&mut events, "c2", Some(DEVICE_RE_ENROL_HELD)).await;
    assert_eq!(notice(&other_held), Some(serde_json::Value::Null));
    assert_eq!(other_held.posting_disabled_reason, None);
    assert_eq!(
        other_held.disabled_reason.as_deref(),
        Some(DEVICE_RE_ENROL_HELD)
    );

    let response = host.call(stale_caller, commit(second.intent_id)).await;
    assert!(
        matches!(response, IpcResponse::Error { code: 409, message, .. }
        if message == DEVICE_RE_ENROL_HELD)
    );
    assert!(matches!(
        Box::pin(governance.re_enrol_everywhere()).await,
        Err(GovernanceRuntimeError::DeviceActRefused(
            DEVICE_RE_ENROL_HELD
        ))
    ));
    let enrol = governance.enrol_device(FRONTIER_COMMUNITY).await;
    assert!(matches!(
        enrol,
        Err(GovernanceRuntimeError::DeviceActRefused(
            DEVICE_RE_ENROL_HELD
        ))
    ));
    for request in [
        LifecycleRequest::CommunityDeviceReEnrol(lifecycle::CommunityDeviceReEnrol),
        LifecycleRequest::CommunityDeviceEnrol(lifecycle::CommunityDeviceEnrol {
            anchor: FRONTIER_COMMUNITY.into(),
        }),
    ] {
        let response = host
            .call(
                Caller::shell(),
                IpcRequest::Community(CommunityRequest::Lifecycle(request)),
            )
            .await;
        assert!(
            matches!(response, IpcResponse::Error { code: 409, message, .. }
            if message == DEVICE_RE_ENROL_HELD)
        );
    }

    // The barrier passes, but an offline Host cannot write the re-enrolment.
    // Releasing the refused write must restore the underlying device state.
    governance
        .unlock_barrier(FRONTIER_COMMUNITY)
        .complete(Some(BarrierPhase::Passed));
    let release_update = next_re_enrol_control(&mut events, FRONTIER_COMMUNITY, None).await;
    assert_eq!(release_update, before.device_re_enrol);
    let other_released =
        next_re_enrol_control(&mut events, "c2", Some("This device is enrolled.")).await;
    assert_eq!(
        other_released.disabled_reason.as_deref(),
        Some("This device is enrolled.")
    );
    assert_eq!(notice(&other_released), Some(serde_json::Value::Null));
    assert_eq!(other_released.posting_disabled_reason, None);
    let released = device_re_enrol_view(&host).await;
    assert_eq!(released.device_status, before.device_status);
    assert_eq!(released.device_re_enrol, before.device_re_enrol);
    assert!(released.catch_up.is_none());
    host.shutdown().await.unwrap();
}
