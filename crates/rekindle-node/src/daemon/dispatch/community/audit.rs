//! A community's audit log and notification default (plan E3.1 F4).

use std::future::{ready, Future};

use rekindle_ipc::protocol::community::audit::{
    AuditLog, NotificationDefaultGet, NotificationDefaultSet,
};
use rekindle_ipc::protocol::{Answer, Handle};

use super::Communities;
use crate::daemon::dispatch::runtime_refused;

impl Handle<AuditLog> for Communities<'_> {
    async fn handle(&self, r: AuditLog) -> Answer<AuditLog> {
        let community = self.anchor(&r.community)?;
        self.governance()
            .audit_log(&community, r.before_timestamp, r.limit)
            .await
            .map_err(|e| runtime_refused(&e, "audit log"))
    }
}

impl Handle<NotificationDefaultGet> for Communities<'_> {
    fn handle(
        &self,
        r: NotificationDefaultGet,
    ) -> impl Future<Output = Answer<NotificationDefaultGet>> + Send {
        ready(
            self.anchor(&r.community)
                .map(|community| self.governance().notification_default(&community)),
        )
    }
}

impl Handle<NotificationDefaultSet> for Communities<'_> {
    async fn handle(&self, r: NotificationDefaultSet) -> Answer<NotificationDefaultSet> {
        let community = self.anchor(&r.community)?;
        self.governance()
            .set_notification_default(&community, &r.level)
            .await
            .map_err(|e| runtime_refused(&e, "notification default"))
    }
}
