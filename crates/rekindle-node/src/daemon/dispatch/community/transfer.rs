//! Community transfer (ADR 0011 "Successor community", plan E3.2 S7s.4):
//! a creator offers the community to a member or withdraws the offer; the
//! member accepts it through the creator-link round.

use rekindle_ipc::protocol::community::lifecycle::{
    CommunityAcceptTransfer, CommunityAnswerSuccessorLink, CommunityOfferTransfer,
    CommunityWithdrawTransfer,
};
use rekindle_ipc::protocol::{Answer, Handle};
use rekindle_types::governance::OpHash;
use rekindle_types::id::PseudonymKey;

use super::{conflict, Communities};

impl Handle<CommunityOfferTransfer> for Communities<'_> {
    async fn handle(&self, r: CommunityOfferTransfer) -> Answer<CommunityOfferTransfer> {
        let community = self.anchor(&r.anchor)?;
        let to = PseudonymKey::from_hex_lossy(&r.transfer_to);
        self.governance()
            .offer_transfer(&community, &to)
            .await
            .map_err(conflict)
    }
}

impl Handle<CommunityWithdrawTransfer> for Communities<'_> {
    async fn handle(&self, r: CommunityWithdrawTransfer) -> Answer<CommunityWithdrawTransfer> {
        let community = self.anchor(&r.anchor)?;
        self.governance()
            .withdraw_transfer(&community)
            .await
            .map_err(conflict)
    }
}

impl Handle<CommunityAcceptTransfer> for Communities<'_> {
    async fn handle(&self, r: CommunityAcceptTransfer) -> Answer<CommunityAcceptTransfer> {
        let community = self.anchor(&r.anchor)?;
        Box::pin(self.governance().accept_transfer(&community))
            .await
            .map_err(conflict)
    }
}

impl Handle<CommunityAnswerSuccessorLink> for Communities<'_> {
    async fn handle(
        &self,
        r: CommunityAnswerSuccessorLink,
    ) -> Answer<CommunityAnswerSuccessorLink> {
        let community = self.anchor(&r.anchor)?;
        let request = OpHash(PseudonymKey::from_hex_lossy(&r.request).0);
        Box::pin(self.governance().answer_successor_link(&community, request))
            .await
            .map_err(conflict)
    }
}
