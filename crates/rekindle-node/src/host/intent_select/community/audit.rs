//! The selection of a audit and notification default request (plans D3.3, E3.1).

use rekindle_ipc::protocol::community::audit;

use super::{community, members, AuditRequest, DaemonContext, Refusal, Selection, Subject};

/// `selection` for the audit and notification default requests.
pub(super) fn selection(
    ctx: &DaemonContext,
    request: &AuditRequest,
    s: &mut Selection,
) -> Result<(), Refusal> {
    if let AuditRequest::NotificationDefaultSet(audit::NotificationDefaultSet {
        community: target,
        ..
    }) = request
    {
        let (id, name) = community(ctx, target)?;

        if matches!(request, AuditRequest::NotificationDefaultSet(_)) {
            s.notifies = members(ctx, &id);
        }
        s.subject = Subject::Community { id, name };
    }
    Ok(())
}
