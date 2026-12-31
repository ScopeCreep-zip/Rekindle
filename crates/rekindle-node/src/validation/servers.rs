//! The Servers view's requests (plan E7.2 G3).

use rekindle_ipc::protocol::servers::{FavouriteAdd, FavouriteRemove, RecentRemove};
use rekindle_ipc::protocol::ServersRequest;
use rekindle_types::game_server::MAX_FAVOURITE_LABEL_LEN;

use super::own_requests::game_id;
use super::{text, Checked};

pub(super) fn check(request: &ServersRequest) -> Checked {
    match request {
        ServersRequest::FavouriteAdd(FavouriteAdd {
            game_id: game,
            label,
            ..
        }) => {
            game_id(*game)?;
            text(label, MAX_FAVOURITE_LABEL_LEN, "label")
        }
        ServersRequest::FavouriteRemove(FavouriteRemove { game_id: game, .. })
        | ServersRequest::RecentRemove(RecentRemove { game_id: game, .. }) => game_id(*game),
        ServersRequest::View(_) | ServersRequest::FavouritesGet(_) | ServersRequest::Refresh(_) => {
            Ok(())
        }
    }
}
