//! Moderation (`host/adapters/governance/moderation.rs`), and the blocks
//! only we see (plan E3.1 F3, D26).

use std::future::{ready, Future};

use rekindle_ipc::protocol::community::members::{
    Ban, BanList, Kick, MemberBlock, MemberBlockList, MemberUnblock, ModReportList, Timeout,
    TimeoutRemove, Unban,
};
use rekindle_ipc::protocol::{Answer, Handle, Refusal};

use super::{failed, Communities};
use crate::daemon::dispatch::runtime_refused;
use crate::host::adapters::channel::refusal;
use crate::host::adapters::governance::moderation::ModerationRefusal;

impl From<ModerationRefusal> for Refusal {
    fn from(refusal: ModerationRefusal) -> Self {
        Self::new(refusal.code().into(), refusal.to_string())
    }
}

impl Handle<Kick> for Communities<'_> {
    async fn handle(&self, r: Kick) -> Answer<Kick> {
        let community = self.attached(&r.community)?;
        Ok(self
            .governance()
            .remove_member(&community, &r.target_pseudonym, r.reason.as_deref())
            .await?)
    }
}

impl Handle<Ban> for Communities<'_> {
    async fn handle(&self, r: Ban) -> Answer<Ban> {
        let community = self.attached(&r.community)?;
        Ok(self
            .governance()
            .ban(&community, &r.target_pseudonym, r.reason.as_deref())
            .await?)
    }
}

impl Handle<Unban> for Communities<'_> {
    async fn handle(&self, r: Unban) -> Answer<Unban> {
        let community = self.attached(&r.community)?;
        Ok(self
            .governance()
            .unban(&community, &r.target_pseudonym)
            .await?)
    }
}

impl Handle<Timeout> for Communities<'_> {
    async fn handle(&self, r: Timeout) -> Answer<Timeout> {
        let community = self.attached(&r.community)?;
        Ok(self
            .governance()
            .timeout(
                &community,
                &r.target_pseudonym,
                r.duration_seconds,
                r.reason.as_deref(),
            )
            .await?)
    }
}

impl Handle<TimeoutRemove> for Communities<'_> {
    async fn handle(&self, r: TimeoutRemove) -> Answer<TimeoutRemove> {
        let community = self.attached(&r.community)?;
        Ok(self
            .governance()
            .remove_timeout(&community, &r.target_pseudonym)
            .await?)
    }
}

/// Read from the merged CRDT state and named from the roster.
impl Handle<BanList> for Communities<'_> {
    async fn handle(&self, r: BanList) -> Answer<BanList> {
        let community = self.anchor(&r.community)?;
        self.governance().ban_list(&community).await.map_err(failed)
    }
}

/// For a member holding `MANAGE_MESSAGES`.
impl Handle<ModReportList> for Communities<'_> {
    fn handle(&self, r: ModReportList) -> impl Future<Output = Answer<ModReportList>> + Send {
        ready(self.anchor(&r.community).and_then(|community| {
            self.governance()
                .mod_reports(&community)
                .map_err(|e| runtime_refused(&e, "moderator queue"))
        }))
    }
}

impl Handle<MemberBlock> for Communities<'_> {
    async fn handle(&self, r: MemberBlock) -> Answer<MemberBlock> {
        let community = self.anchor(&r.community)?;
        self.channel()
            .block_member(&community, &r.target_pseudonym)
            .await
            .map_err(|e| refusal(&e, "member block"))
    }
}

impl Handle<MemberUnblock> for Communities<'_> {
    async fn handle(&self, r: MemberUnblock) -> Answer<MemberUnblock> {
        let community = self.anchor(&r.community)?;
        self.channel()
            .unblock_member(&community, &r.target_pseudonym)
            .await
            .map_err(|e| refusal(&e, "member unblock"))
    }
}

impl Handle<MemberBlockList> for Communities<'_> {
    async fn handle(&self, r: MemberBlockList) -> Answer<MemberBlockList> {
        let community = self.anchor(&r.community)?;
        self.channel()
            .blocked_members(&community)
            .await
            .map_err(|e| refusal(&e, "blocked members"))
    }
}
