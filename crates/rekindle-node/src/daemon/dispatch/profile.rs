//! Our own profile, and what a friend's shows (plans E1.1, E7.2), one
//! implementation on both hosts, over `host::own_profile`.

use rekindle_ipc::protocol::profile::{
    AvatarGet, BioGet, FriendBioGet, SetAvatar, SetBio, SetNickname,
};
use rekindle_ipc::protocol::{Answer, Handle, IpcResponse, Lane, ProfileRequest, Refusal};

use super::DaemonContext;
use crate::daemon::dispatch::StateServes;
use crate::daemon::DaemonState;
use crate::host::own_profile;

/// Route one profile request: the router's one arm for the domain.
pub(crate) async fn route(
    ctx: &DaemonContext,
    state: DaemonState,
    request: ProfileRequest,
) -> IpcResponse {
    request.route(&Profile { ctx, state }).await
}

/// What answers every request about a profile.
struct Profile<'a> {
    ctx: &'a DaemonContext,
    state: DaemonState,
}

impl Profile<'_> {
    /// Our bio, or with `friend` the one they last sent us.
    async fn bio(&self, friend: Option<String>) -> Answer<BioGet> {
        self.state.queryable()?;
        let (db, owner) = self.ctx.require_identity()?;
        db.call(move |conn| match friend {
            None => rekindle_db::repo::bio::own(conn, &owner),
            Some(peer) => rekindle_db::repo::bio::friend(conn, &owner, &peer),
        })
        .await
        .map_err(|e| Refusal::new(500, format!("bio not read: {e}")))
    }
}

/// Needs an unlocked identity, not the network. The name is ours at once
/// (the identity row, the registry, the session) and reaches the profile when
/// it can: now if the profile is held, else when the own-records stage
/// publishes it with the name as it then stands (walk 23 B12: a rename one
/// second after login was refused while the node was still detached).
impl Handle<SetNickname> for Profile<'_> {
    async fn handle(&self, request: SetNickname) -> Answer<SetNickname> {
        self.state.queryable()?;
        let name = request.display_name.trim();
        own_profile::set_nickname(self.ctx, name)
            .await
            .map_err(|e| Refusal::new(500, e))?;
        Ok(name.to_owned())
    }
}

impl Handle<BioGet> for Profile<'_> {
    async fn handle(&self, _: BioGet) -> Answer<BioGet> {
        self.bio(None).await
    }
}

impl Handle<FriendBioGet> for Profile<'_> {
    async fn handle(&self, request: FriendBioGet) -> Answer<FriendBioGet> {
        self.bio(Some(request.public_key)).await
    }
}

/// Once its review was committed (plan E7.2): stored in `identity.bio` (blank
/// removes it) and sent to every accepted friend as a ratchet-sealed
/// `ProfileBio`.
impl Handle<SetBio> for Profile<'_> {
    async fn handle(&self, request: SetBio) -> Answer<SetBio> {
        self.state.serves(Lane::Write)?;
        let (db, owner) = self.ctx.require_identity()?;
        let bio = rekindle_types::presence::limits::bio(&request.bio)
            .map_err(|e| Refusal::new(400, format!("invalid bio: {e}")))?
            .map(str::to_string);
        let stored = bio.clone();
        db.call(move |conn| rekindle_db::repo::bio::set_own(conn, &owner, stored.as_deref()))
            .await
            .map_err(|e| Refusal::new(500, format!("bio not saved: {e}")))?;
        let friends = crate::host::adapters::friends::HostFriends::of(self.ctx);
        let reached =
            rekindle_transport::operations::friend::bio::send_to_friends(&friends, bio.clone())
                .await;
        tracing::debug!(reached, "bio sent to friends");
        Ok(bio)
    }
}

impl Handle<SetAvatar> for Profile<'_> {
    async fn handle(&self, request: SetAvatar) -> Answer<SetAvatar> {
        self.state.serves(Lane::Write)?;
        own_profile::set_avatar(self.ctx, request.image, request.kind)
            .await
            .map_err(|e| Refusal::new(400, e))
    }
}

impl Handle<AvatarGet> for Profile<'_> {
    async fn handle(&self, request: AvatarGet) -> Answer<AvatarGet> {
        self.state.queryable()?;
        own_profile::avatar(self.ctx, &request.public_key)
            .await
            .map_err(|e| Refusal::new(500, e))
    }
}
