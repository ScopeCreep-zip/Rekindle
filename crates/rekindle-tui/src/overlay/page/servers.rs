//! Game servers, and the games that can be started.

use rekindle_client::fmt::{not_joinable, server_refusal};
use rekindle_client::{ClientError, DaemonClient};
use rekindle_ipc::protocol::{game, servers, IpcRequest};
use rekindle_types::dto::servers::{
    Joinability, ServerCategoryKind, ServerInfo, ServerRow, ServerVerdict,
};
use rekindle_types::game_server::{JoinSource, ServerAddress};

use super::{launch, read_address, Contents};
use crate::overlay::picker::{Choice, Does};

pub(super) async fn servers(client: &DaemonClient) -> Result<Contents, ClientError> {
    let view = client.ask(servers::View).await?;
    let games = client.ask(game::InstalledGet).await?;
    let mut page = Contents::titled("Servers");
    let refresh = Does::Ask(Box::new(IpcRequest::from(servers::Refresh)));
    page.entry(
        "Ask every server who is on it",
        "",
        Some("Each server sees your IP address".to_owned()),
        vec![Choice::new("Ask", allowed(view.refresh, || Ok(refresh)))],
    );
    for category in &view.categories {
        page.heading(match (category.kind, &category.community) {
            (ServerCategoryKind::Favourites, _) => "Favourites",
            (ServerCategoryKind::Recent, _) => "Recent",
            (ServerCategoryKind::Friends, _) => "Friends",
            (ServerCategoryKind::Community, Some(community)) => &community.name,
            (ServerCategoryKind::Community, None) => "Community",
        });
        for row in &category.rows {
            let mut detail = vec![row.address.clone()];
            detail.extend(
                row.friend
                    .as_ref()
                    .map(|friend| friend.display_name.clone()),
            );
            detail.extend(server_info(&row.info));
            let label = if row.label.is_empty() {
                row.game_name.clone()
            } else {
                format!("{}  {}", row.game_name, row.label)
            };
            page.entry(&label, "", Some(detail.join("  ")), server_choices(row));
        }
        if category.rows.is_empty() {
            page.note("None");
        }
    }
    page.heading("Games you can start");
    for game in games {
        let start = if game.launchable {
            Ok(launch(game.game_id, None, JoinSource::Installed))
        } else {
            Err("Rekindle cannot start it here".to_owned())
        };
        page.entry(&game.game_name, "", None, vec![Choice::new("Start", start)]);
    }
    Ok(page)
}

fn server_info(info: &ServerInfo) -> Option<String> {
    match info {
        ServerInfo::NotQueried => None,
        ServerInfo::Querying => Some("asking".to_owned()),
        ServerInfo::Answered {
            name,
            map,
            players,
            max_players,
            ping_ms,
        } => Some(format!(
            "{name}  {map}  {players}/{max_players}  {ping_ms} ms"
        )),
        ServerInfo::Unanswered { reason } => Some(reason.clone()),
    }
}

fn allowed(
    verdict: ServerVerdict,
    does: impl FnOnce() -> Result<Does, String>,
) -> Result<Does, String> {
    match verdict {
        ServerVerdict::Allowed => does(),
        ServerVerdict::Refused { reason } => Err(server_refusal(reason).to_owned()),
    }
}

fn server_choices(row: &ServerRow) -> Vec<Choice> {
    let no_game = || {
        let reason = rekindle_types::dto::servers::ServerRefusal::NoNumericGame;
        server_refusal(reason).to_owned()
    };
    let named = |build: fn(u32, ServerAddress, String) -> IpcRequest| {
        let game_id = row.game_id.ok_or_else(no_game)?;
        let request = build(game_id, read_address(&row.address)?, row.label.clone());
        Ok(Does::Ask(Box::new(request)))
    };
    let join = match row.join.joinability {
        Joinability::NotJoinable { reason } => Err(not_joinable(reason).to_owned()),
        Joinability::Joinable => row.join.game_id.ok_or_else(no_game).and_then(|game_id| {
            let server = row.join.server.as_deref().map(read_address).transpose()?;
            Ok(launch(game_id, server, row.join.launch_source))
        }),
    };
    vec![
        Choice::new("Join", join),
        Choice::new(
            "Add to favourites",
            allowed(row.add_favourite, || {
                named(|game_id, server, label| {
                    IpcRequest::from(servers::FavouriteAdd {
                        game_id,
                        server,
                        label,
                    })
                })
            }),
        ),
        Choice::new(
            "Remove",
            allowed(row.remove, || match row.source {
                JoinSource::Recent => named(|game_id, server, _| {
                    IpcRequest::from(servers::RecentRemove { game_id, server })
                }),
                _ => named(|game_id, server, _| {
                    IpcRequest::from(servers::FavouriteRemove { game_id, server })
                }),
            }),
        ),
        Choice::new("Copy the address", Ok(Does::Copy(row.address.clone()))),
    ]
}
