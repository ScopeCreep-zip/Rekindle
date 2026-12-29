//! Friends, session resets and verification on both hosts (plans E2.1,
//! E2.3): each request runs the ported operation (`operations::friend`)
//! over the Host (`HostFriends`), and answers with the type the request
//! names (`rekindle_ipc::protocol::Request::Answer`).

use rekindle_ipc::protocol::friend::{
    Accept, AddFromCode, AddFromInvite, Block, BlockedList, CancelRequest, ClearVerification, Code,
    GroupCreate, GroupDelete, GroupMove, GroupRename, InviteCancel, InviteCreate, InviteList, List,
    MarkVerified, Reinitiate, Reject, Remove, Requests, ResetAccept, ResetDecline, ResetStart,
    RetryHandshake, RotationAccept, RotationDecline, SafetyNumber, SetNickname, TokenRotate,
    Unblock,
};
use rekindle_ipc::protocol::{FriendRequest, Handle, IpcResponse, Lane, Refusal, Request};
use rekindle_transport::operations::friend::{self as ops, FriendError};
use rekindle_types::dto::friends::FriendGroupCreated;

use super::{state_error, DaemonContext};
use crate::daemon::DaemonState;
use crate::host::adapters::friends::{release_reset_hold, HostFriends};
use crate::host::gate::Acknowledged;

/// Why a friend operation did not run, as every frontend is told.
pub(super) fn refusal(e: &FriendError) -> Refusal {
    let code = match e {
        FriendError::Invalid(_) => 400,
        FriendError::NotFound(_) => 404,
        FriendError::Conflict(_) => 409,
        FriendError::StaleDraft => rekindle_types::draft::STALE,
        FriendError::Locked => 423,
        FriendError::NotReady(_) => 503,
        FriendError::Failed(_) => 500,
    };
    Refusal::new(code, e.to_string())
}

/// `result` as a response, for a request that is not yet a type with an
/// answer of its own: reading, the prekey status and the game invite.
/// Nothing ties `T` to the request here, which is the defect
/// [`Handle`] removes; each caller goes as its domain is declared the way
/// the friend requests are. An action answers `null`, never an object made
/// up for it.
pub(super) fn untyped<T: serde::Serialize>(result: Result<T, FriendError>) -> IpcResponse {
    match result {
        Ok(value) => IpcResponse::ok(&value),
        Err(e) => refusal(&e).into(),
    }
}

/// The refusal of a request the Host's state cannot serve: a query needs a
/// queryable state; a write, an operational one.
pub(super) fn refused_in(state: DaemonState, lane: Lane) -> Option<IpcResponse> {
    if lane == Lane::Query {
        (!state.can_query()).then(|| state_error(state, "query"))
    } else {
        (!state.can_write()).then(|| state_error(state, "write"))
    }
}

/// Route one friend request: the router's one arm for the domain.
pub(crate) async fn route(
    ctx: &DaemonContext,
    state: DaemonState,
    request: FriendRequest,
    acknowledged: Acknowledged,
) -> IpcResponse {
    if let Some(refused) = refused_in(state, request.lane()) {
        return refused;
    }
    let friends = Friends {
        ctx,
        host: HostFriends::of(ctx),
        acknowledged,
    };
    request.route(&friends).await
}

/// What answers every friend request.
struct Friends<'a> {
    ctx: &'a DaemonContext,
    host: HostFriends,
    /// What committing the request's review acknowledged: an accepted
    /// session reset that was held on the peer's verified key changing
    /// acknowledges the change with its own write.
    acknowledged: Acknowledged,
}

/// What a handler of `R` returns.
pub(super) type Answer<R> = Result<<R as Request>::Answer, Refusal>;

/// `result` as a request's answer.
pub(super) fn answered<T>(result: Result<T, FriendError>) -> Result<T, Refusal> {
    result.map_err(|e| refusal(&e))
}

impl Handle<AddFromCode> for Friends<'_> {
    async fn handle(&self, r: AddFromCode) -> Answer<AddFromCode> {
        let code = rekindle_types::friend_code::FriendCode::parse(&r.code)
            .map_err(|e| Refusal::new(400, e.to_string()))?;
        answered(ops::add(&self.host, &code, &r.message).await)
    }
}

impl Handle<Accept> for Friends<'_> {
    async fn handle(&self, r: Accept) -> Answer<Accept> {
        answered(ops::accept(&self.host, &r.public_key).await)
    }
}

impl Handle<Reject> for Friends<'_> {
    async fn handle(&self, r: Reject) -> Answer<Reject> {
        answered(ops::reject(&self.host, &r.public_key).await)
    }
}

impl Handle<Remove> for Friends<'_> {
    async fn handle(&self, r: Remove) -> Answer<Remove> {
        answered(ops::remove(&self.host, &r.public_key).await)
    }
}

impl Handle<List> for Friends<'_> {
    fn handle(&self, _: List) -> impl std::future::Future<Output = Answer<List>> + Send {
        std::future::ready(Ok(ops::friends(&self.host)))
    }
}

impl Handle<Requests> for Friends<'_> {
    async fn handle(&self, _: Requests) -> Answer<Requests> {
        answered(ops::pending(&self.host).await)
    }
}

impl Handle<CancelRequest> for Friends<'_> {
    async fn handle(&self, r: CancelRequest) -> Answer<CancelRequest> {
        answered(ops::cancel(&self.host, &r.public_key).await)
    }
}

impl Handle<RetryHandshake> for Friends<'_> {
    async fn handle(&self, r: RetryHandshake) -> Answer<RetryHandshake> {
        let host = &self.host;
        answered(
            rekindle_transport::operations::prekeys::retry_first_contact(host, &r.public_key).await,
        )
    }
}

impl Handle<AddFromInvite> for Friends<'_> {
    async fn handle(&self, r: AddFromInvite) -> Answer<AddFromInvite> {
        answered(ops::from_invite(&self.host, &r.invite).await)
    }
}

impl Handle<InviteCreate> for Friends<'_> {
    async fn handle(&self, _: InviteCreate) -> Answer<InviteCreate> {
        answered(ops::create_invite(&self.host).await)
    }
}

impl Handle<InviteList> for Friends<'_> {
    async fn handle(&self, _: InviteList) -> Answer<InviteList> {
        answered(ops::invites(&self.host).await)
    }
}

impl Handle<InviteCancel> for Friends<'_> {
    async fn handle(&self, r: InviteCancel) -> Answer<InviteCancel> {
        answered(ops::cancel_invite(&self.host, &r.invite_id).await)
    }
}

impl Handle<Code> for Friends<'_> {
    async fn handle(&self, _: Code) -> Answer<Code> {
        answered(ops::code::own(&self.host).await)
    }
}

impl Handle<TokenRotate> for Friends<'_> {
    async fn handle(&self, _: TokenRotate) -> Answer<TokenRotate> {
        answered(ops::code::rotate_token(&self.host).await)
    }
}

impl Handle<Block> for Friends<'_> {
    async fn handle(&self, r: Block) -> Answer<Block> {
        answered(ops::block(&self.host, &r.public_key).await)
    }
}

impl Handle<Unblock> for Friends<'_> {
    async fn handle(&self, r: Unblock) -> Answer<Unblock> {
        answered(ops::unblock(&self.host, &r.public_key).await)
    }
}

impl Handle<BlockedList> for Friends<'_> {
    async fn handle(&self, _: BlockedList) -> Answer<BlockedList> {
        answered(ops::blocked(&self.host).await)
    }
}

impl Handle<SetNickname> for Friends<'_> {
    async fn handle(&self, r: SetNickname) -> Answer<SetNickname> {
        answered(ops::set_nickname(&self.host, &r.public_key, r.nickname.as_deref()).await)
    }
}

impl Handle<GroupCreate> for Friends<'_> {
    async fn handle(&self, r: GroupCreate) -> Answer<GroupCreate> {
        answered(ops::create_group(&self.host, &r.name).await)
            .map(|group_id| FriendGroupCreated { group_id })
    }
}

impl Handle<GroupRename> for Friends<'_> {
    async fn handle(&self, r: GroupRename) -> Answer<GroupRename> {
        answered(ops::rename_group(&self.host, r.group_id, &r.name).await)
    }
}

impl Handle<GroupMove> for Friends<'_> {
    async fn handle(&self, r: GroupMove) -> Answer<GroupMove> {
        answered(ops::move_to_group(&self.host, &r.public_key, r.group_id).await)
    }
}

impl Handle<GroupDelete> for Friends<'_> {
    async fn handle(&self, r: GroupDelete) -> Answer<GroupDelete> {
        answered(ops::delete_group(&self.host, r.group_id).await)
    }
}

impl Handle<ResetStart> for Friends<'_> {
    async fn handle(&self, r: ResetStart) -> Answer<ResetStart> {
        answered(ops::session_reset::start(&self.host, &r.public_key).await)
    }
}

/// A re-initiation the backend held (ruling Q1) is the same reset, run
/// only on the user's commit.
impl Handle<Reinitiate> for Friends<'_> {
    async fn handle(&self, r: Reinitiate) -> Answer<Reinitiate> {
        answered(ops::session_reset::start(&self.host, &r.public_key).await)
    }
}

impl Handle<ResetAccept> for Friends<'_> {
    async fn handle(&self, r: ResetAccept) -> Answer<ResetAccept> {
        let key_change = self.acknowledged.key_change;
        let accepted = ops::session_reset::accept(&self.host, &r.public_key, key_change).await;
        if accepted.is_ok() {
            release_reset_hold(self.ctx, &r.public_key);
        }
        answered(accepted)
    }
}

impl Handle<ResetDecline> for Friends<'_> {
    async fn handle(&self, r: ResetDecline) -> Answer<ResetDecline> {
        // The request is answered whether or not the decline reaches them.
        let declined = ops::session_reset::decline(&self.host, &r.public_key).await;
        release_reset_hold(self.ctx, &r.public_key);
        answered(declined)
    }
}

impl Handle<RotationAccept> for Friends<'_> {
    async fn handle(&self, r: RotationAccept) -> Answer<RotationAccept> {
        answered(ops::identity_rotation::accept(&self.host, &r.public_key, &r.new_key).await)
    }
}

impl Handle<RotationDecline> for Friends<'_> {
    fn handle(
        &self,
        r: RotationDecline,
    ) -> impl std::future::Future<Output = Answer<RotationDecline>> + Send {
        std::future::ready(answered(ops::identity_rotation::decline(
            &self.host,
            &r.public_key,
            &r.new_key,
        )))
    }
}

impl Handle<SafetyNumber> for Friends<'_> {
    async fn handle(&self, r: SafetyNumber) -> Answer<SafetyNumber> {
        answered(ops::verification::view(&self.host, &r.peer).await)
    }
}

impl Handle<MarkVerified> for Friends<'_> {
    async fn handle(&self, r: MarkVerified) -> Answer<MarkVerified> {
        answered(ops::verification::mark_verified(&self.host, &r.peer).await)
    }
}

impl Handle<ClearVerification> for Friends<'_> {
    async fn handle(&self, r: ClearVerification) -> Answer<ClearVerification> {
        answered(ops::verification::clear_verification(&self.host, &r.peer).await)
    }
}
