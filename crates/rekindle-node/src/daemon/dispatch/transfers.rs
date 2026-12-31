//! The file transfers (plan E7.2 G12, SK2-G design §4), answered by the
//! Host's transfer driver (`host::transfers`) on both hosts.

use rekindle_ipc::protocol::transfer::{List, Open, Remove, Start, Stop};
use rekindle_ipc::protocol::{Answer, Handle, IpcResponse, Refusal, TransferRequest};
use rekindle_types::dto::skin_run::{ShellOp, SkinRun};
use rekindle_types::dto::transfer::{TransferReveal, TransferRow, TransferTarget};

use super::DaemonContext;
use crate::host::adapters::files::HostFiles;
use crate::host::transfers::{self, DownloadEnd, TransferRefused};

/// Route one transfer request: the router's one arm for the domain.
pub(super) async fn route(ctx: &DaemonContext, request: TransferRequest) -> IpcResponse {
    request.route(&Transfers { ctx }).await
}

/// What answers every transfer request.
struct Transfers<'a> {
    ctx: &'a DaemonContext,
}

fn refused(r: &TransferRefused, what: &str) -> Refusal {
    match r {
        TransferRefused::Locked => Refusal::new(423, format!("{what}: no identity is unlocked")),
        TransferRefused::Db(e) => Refusal::new(500, format!("{what}: {e}")),
    }
}

/// How a download ended, as its request's answer.
pub(super) fn ended(end: Result<DownloadEnd, TransferRefused>, what: &str) -> Result<(), Refusal> {
    match end {
        Ok(DownloadEnd::Done) => Ok(()),
        Ok(DownloadEnd::Stopped) => Err(Refusal::new(409, format!("{what}: stopped"))),
        Ok(DownloadEnd::Failed(e)) => Err(super::community::files_refused(&e, what)),
        Err(r) => Err(refused(&r, what)),
    }
}

impl Transfers<'_> {
    /// The stored transfer of `attachment_id`; 404 when there is none.
    async fn stored(&self, attachment_id: &str, what: &str) -> Result<TransferRow, Refusal> {
        transfers::get(self.ctx, attachment_id)
            .await
            .map_err(|r| refused(&r, what))?
            .ok_or_else(|| Refusal::new(404, format!("no transfer {attachment_id}")))
    }

    /// A never-fetched attachment's start without a destination: the shell's
    /// save dialog, named after the offer's sanitized filename. 404 when no
    /// message of the channel offers it.
    async fn choose_dest(&self, attachment_id: String, target: TransferTarget) -> Answer<Start> {
        let TransferTarget::Channel { channel_id, .. } = &target;
        let files = HostFiles::new(super::adapter(self.ctx));
        let record = files
            .info(channel_id, &attachment_id)
            .await
            .map_err(|e| super::community::files_refused(&e, "start transfer"))?
            .ok_or_else(|| {
                Refusal::new(
                    404,
                    format!("start transfer: no message offers {attachment_id}"),
                )
            })?;
        Ok(Some(SkinRun::Shell(ShellOp::ChooseDownloadDest {
            suggested_name: rekindle_files::sanitize_filename(&record.filename),
            attachment_id,
            target,
        })))
    }
}

impl Handle<List> for Transfers<'_> {
    async fn handle(&self, _: List) -> Answer<List> {
        transfers::list(self.ctx)
            .await
            .map_err(|r| refused(&r, "transfer list"))
    }
}

/// Resume a stored transfer from its checkpoint, or start a never-fetched
/// attachment: first asking the shell where to save it, exactly as
/// `download_attachment`'s save dialog does
/// (`src-tauri/src/services/community_files_runtime.rs`
/// `download_with_dialog`, `docs/architecture/files.md` "Download").
impl Handle<Start> for Transfers<'_> {
    async fn handle(&self, r: Start) -> Answer<Start> {
        let what = "start transfer";
        let Start {
            attachment_id,
            target,
            dest,
        } = r;
        let stored = transfers::get(self.ctx, &attachment_id)
            .await
            .map_err(|r| refused(&r, what))?;
        let (target, dest) = match (stored, dest) {
            (Some(row), None) if row.target == target => {
                if !row.state.resumable() {
                    return Err(Refusal::new(
                        409,
                        format!("{what}: {attachment_id} is {}", row.state.as_str()),
                    ));
                }
                (row.target, row.dest_path)
            }
            (Some(_), _) => {
                return Err(Refusal::new(
                    409,
                    format!("{what}: {attachment_id} is already a transfer; resume it as stored"),
                ))
            }
            (None, Some(dest)) => (target, dest),
            (None, None) => return self.choose_dest(attachment_id, target).await,
        };
        let end = transfers::download(self.ctx, target, &attachment_id, dest.into()).await;
        ended(end, what).map(|()| None)
    }
}

impl Handle<Stop> for Transfers<'_> {
    fn handle(&self, r: Stop) -> impl std::future::Future<Output = Answer<Stop>> + Send {
        let running = transfers::stop(self.ctx, &r.attachment_id);
        std::future::ready(if running {
            Ok(())
        } else {
            Err(Refusal::new(
                409,
                format!("stop transfer: {} is not running", r.attachment_id),
            ))
        })
    }
}

impl Handle<Open> for Transfers<'_> {
    async fn handle(&self, r: Open) -> Answer<Open> {
        let row = self.stored(&r.attachment_id, "open transfer").await?;
        transfers::revealable(&row)
            .map(|path| TransferReveal { path })
            .ok_or_else(|| {
                Refusal::new(
                    409,
                    format!("open transfer: {} has no finished file", r.attachment_id),
                )
            })
    }
}

impl Handle<Remove> for Transfers<'_> {
    async fn handle(&self, r: Remove) -> Answer<Remove> {
        let what = "remove transfer";
        let row = self.stored(&r.attachment_id, what).await?;
        transfers::remove(self.ctx, &row, r.delete_file)
            .await
            .map_err(|r| refused(&r, what))
    }
}
