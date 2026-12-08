//! Device choices are local to the unlocked identity's database. The
//! desktop uses the saved IDs to change capture or playback in its running
//! session. A daemon can read and write the same preferences through IPC.

use rekindle_db::repo::preferences;
use rekindle_ipc::protocol::IpcResponse;
use rekindle_types::preferences::MediaDeviceChoice;

use crate::daemon::dispatch::DaemonContext;

pub(crate) fn validate(choice: &MediaDeviceChoice) -> Result<(), IpcResponse> {
    let identifiers = match choice {
        MediaDeviceChoice::Input { id } | MediaDeviceChoice::Output { id } => [id.as_deref(), None],
        MediaDeviceChoice::Camera { id, label } => [id.as_deref(), label.as_deref()],
    };
    if identifiers
        .into_iter()
        .flatten()
        .any(|id| id.trim().is_empty() || id.len() > 1024 || id.contains('\0'))
    {
        return Err(IpcResponse::error(400, "Invalid media device identifier"));
    }
    Ok(())
}

pub(crate) async fn read(ctx: &DaemonContext) -> IpcResponse {
    let (db, owner) = match (ctx.require_db(), ctx.require_owner()) {
        (Ok(db), Ok(owner)) => (db, owner),
        (Err(e), _) | (_, Err(e)) => return e,
    };
    match db.call(move |conn| preferences::load(conn, &owner)).await {
        Ok(prefs) => IpcResponse::ok(&prefs),
        Err(e) => IpcResponse::error(500, format!("media devices not read: {e}")),
    }
}

pub(crate) async fn select(ctx: &DaemonContext, choice: MediaDeviceChoice) -> IpcResponse {
    let (db, owner) = match (ctx.require_db(), ctx.require_owner()) {
        (Ok(db), Ok(owner)) => (db, owner),
        (Err(e), _) | (_, Err(e)) => return e,
    };
    let saved = db
        .call(move |conn| {
            // One job on the database connection owns the read and write.
            let mut prefs = preferences::load(conn, &owner)?;
            match choice {
                MediaDeviceChoice::Input { id } => prefs.input_device = id,
                MediaDeviceChoice::Output { id } => prefs.output_device = id,
                MediaDeviceChoice::Camera { id, label } => {
                    prefs.video_device_id = id;
                    prefs.video_device_label = label;
                }
            }
            preferences::save(conn, &owner, &prefs)?;
            Ok(prefs)
        })
        .await;
    match saved {
        Ok(prefs) => IpcResponse::ok(&prefs),
        Err(e) => IpcResponse::error(500, format!("media device choice not saved: {e}")),
    }
}

#[cfg(test)]
#[path = "media_devices_tests.rs"]
mod tests;
