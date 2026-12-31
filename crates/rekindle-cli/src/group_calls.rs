//! Render the Host's verified group calls.

use rekindle_client::DaemonClient;
use rekindle_ipc::protocol::{group_calls, GroupCallRequest, IpcRequest};
use rekindle_types::dto::group_ring::{GroupRingLeg, GroupRingLegState, GroupRingStatus};
use rekindle_types::subscription_events::{CallEvent, SubscriptionEvent, SubscriptionFilter};

use crate::{
    cli::GroupCallCmd,
    friend_ref, helpers,
    output::{format, OutputMode},
};

pub async fn dispatch(
    cmd: &GroupCallCmd,
    client: &DaemonClient,
    mode: OutputMode,
) -> anyhow::Result<()> {
    let request = match cmd {
        GroupCallCmd::Start {
            group_id,
            members,
            video,
        } => GroupCallRequest::Start(group_calls::Start {
            group_id: group_id.clone(),
            invitees: friend_ref::resolve_for_ring(client, members).await?,
            video: *video,
        }),
        GroupCallCmd::Join { call_id } => GroupCallRequest::Join(group_calls::Join {
            call_id: call_id.clone(),
        }),
        GroupCallCmd::Decline { call_id } => GroupCallRequest::Decline(group_calls::Decline {
            call_id: call_id.clone(),
        }),
        GroupCallCmd::End { call_id } => GroupCallRequest::End(group_calls::End {
            call_id: call_id.clone(),
        }),
        GroupCallCmd::Mute { caller, seconds } => {
            GroupCallRequest::MuteCaller(group_calls::MuteCaller {
                peer: friend_ref::resolve_for_ring(client, std::slice::from_ref(caller))
                    .await?
                    .remove(0),
                duration_ms: u64::from(*seconds) * 1_000,
            })
        }
        GroupCallCmd::Status { call_id } => {
            let status = status(client, call_id).await?;
            return print_status(status.as_ref(), mode);
        }
        GroupCallCmd::Watch { call_id } => return watch(client, mode, call_id).await,
    };
    format::print_structured(
        &helpers::send(client, IpcRequest::GroupCall(request)).await?,
        mode,
    )
}

async fn status(client: &DaemonClient, call_id: &str) -> anyhow::Result<Option<GroupRingStatus>> {
    let request = GroupCallRequest::Status(group_calls::Status {
        call_id: call_id.to_owned(),
    });
    Ok(serde_json::from_value(
        helpers::send(client, IpcRequest::GroupCall(request)).await?,
    )?)
}

fn print_status(status: Option<&GroupRingStatus>, mode: OutputMode) -> anyhow::Result<()> {
    if mode.is_structured() {
        return format::print_jsonl(&status);
    }
    if let Some(status) = status {
        for leg in &status.legs {
            format::print_text(&leg_text(leg))?;
        }
    } else {
        format::print_text("No outgoing group ring for this call.")?;
    }
    Ok(())
}

fn leg_text(leg: &GroupRingLeg) -> String {
    let state = match leg.state {
        GroupRingLegState::Pending => "Calling…",
        GroupRingLegState::Confirmed => "Ringing",
        GroupRingLegState::Withdrawn => "Ended",
        GroupRingLegState::NotReached => "Not reached",
    };
    format!(
        "{}  {state}",
        rekindle_utils::text::sanitize_for_display(&leg.display_name)
    )
}

async fn watch(client: &DaemonClient, mode: OutputMode, id: &str) -> anyhow::Result<()> {
    let events =
        crate::watch::subscribe(client, vec![SubscriptionFilter::call(id.to_owned())]).await?;
    let mut status = status(client, id).await?;
    if status.is_some() {
        print_status(status.as_ref(), mode)?;
    }
    crate::watch::print_events(events, mode, |event| {
        let SubscriptionEvent::Call(event) = event else {
            return None;
        };
        match event {
            CallEvent::GroupRingConfirmed { leg_ordinal, .. }
            | CallEvent::GroupRingWithdrawn { leg_ordinal, .. }
            | CallEvent::GroupRingNotReached { leg_ordinal, .. } => {
                let state = match event {
                    CallEvent::GroupRingConfirmed { .. } => GroupRingLegState::Confirmed,
                    CallEvent::GroupRingWithdrawn { .. } => GroupRingLegState::Withdrawn,
                    _ => GroupRingLegState::NotReached,
                };
                let leg = status
                    .as_mut()?
                    .legs
                    .iter_mut()
                    .find(|leg| leg.ordinal == *leg_ordinal)?;
                leg.state = state;
                Some(leg_text(leg))
            }
            CallEvent::Incoming { display_name, .. } => Some(format!(
                "Incoming group call from {}",
                rekindle_utils::text::sanitize_for_display(display_name),
            )),
            CallEvent::Connected { .. } => Some("Group call connected".into()),
            CallEvent::Ended { .. } => {
                status = None;
                Some("Group call ended".into())
            }
            _ => None,
        }
    })
    .await
}
