//! Group DM commands (plan E2.6): create, accept, decline, leave, rename, invite, send,
//! list and messages, each one Host request; members are named as
//! [`friend_ref`] reads them.

use rekindle_client::DaemonClient;
use rekindle_ipc::protocol::group_dm;

use crate::cli::GroupDmCmd;
use crate::friend_ref;
use crate::helpers::{self, ask_and_print as shown};
use crate::history_page;
use crate::output::format;
use crate::output::OutputMode;

pub async fn dispatch(
    cmd: &GroupDmCmd,
    client: &DaemonClient,
    mode: OutputMode,
) -> anyhow::Result<()> {
    match cmd {
        GroupDmCmd::Call(command) => crate::group_calls::dispatch(command, client, mode).await,
        GroupDmCmd::Create {
            name,
            members,
            origin_peer,
        } => {
            let create = group_dm::Create {
                name: name.clone(),
                members: friend_ref::resolve_all(client, members).await?,
                origin_peer: friend_ref::resolve_opt(client, origin_peer.as_deref()).await?,
            };
            shown(client, create, mode).await
        }
        GroupDmCmd::Accept { group_id } => {
            let group_id = group_id.clone();
            shown(client, group_dm::Accept { group_id }, mode).await
        }
        GroupDmCmd::Decline { group_id } => {
            let group_id = group_id.clone();
            shown(client, group_dm::Decline { group_id }, mode).await
        }
        GroupDmCmd::Leave { group_id } => {
            let group_id = group_id.clone();
            shown(client, group_dm::Leave { group_id }, mode).await
        }
        GroupDmCmd::Rename { group_id, name } => {
            let rename = group_dm::Rename {
                group_id: group_id.clone(),
                name: name.clone(),
            };
            shown(client, rename, mode).await
        }
        GroupDmCmd::Invite { group_id, members } => {
            let invite = group_dm::Invite {
                group_id: group_id.clone(),
                members: friend_ref::resolve_all(client, members).await?,
            };
            shown(client, invite, mode).await
        }
        GroupDmCmd::Send {
            group_id,
            text,
            reply_to,
        } => {
            let send = group_dm::Send {
                group_id: group_id.clone(),
                body: text.clone(),
                reply_to: reply_to.clone(),
                draft: None,
            };
            shown(client, send, mode).await
        }
        GroupDmCmd::List => shown(client, group_dm::List, mode).await,
        GroupDmCmd::Messages {
            group_id,
            limit,
            before,
        } => {
            let messages = group_dm::Messages {
                group_id: group_id.clone(),
                limit: *limit,
                before: before.clone(),
            };
            let page = helpers::ask(client, messages).await?;
            format::print_structured(&history_page::shown(page)?, mode)
        }
    }
}
