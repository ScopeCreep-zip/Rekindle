//! Snapshot the Host's last community view when the join is withdrawn.

use rekindle_types::dto::community::CommunityView;

use super::op_publications;
use crate::host::adapters::governance::{HoldEnd, HostGovernance};

impl HostGovernance {
    /// Capture the withdrawal's last view while the community is still held.
    pub(in crate::host::adapters::governance) async fn withdrawal_view(
        &self,
        id: &str,
        end: HoldEnd,
    ) -> Option<CommunityView> {
        let withdrawal = end.withdrawal()?;
        let mut view = {
            let shown = self.ctx.skin.grounds.get();
            let held = self.ctx.communities.map().read();
            self.project(held.get(id)?, self.ctx.clock.now_secs(), shown.as_deref())
        };
        super::super::hold_end::project_withdrawal(&mut view, withdrawal);
        view.op_publications = op_publications(&self.ctx, id).await;
        Some(view)
    }
}
