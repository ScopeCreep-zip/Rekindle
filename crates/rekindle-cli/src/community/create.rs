//! `community create`: the community, then its icon.

use std::path::Path;

use anyhow::Context;
use rekindle_client::DaemonClient;
use rekindle_ipc::protocol::community::{lifecycle, settings};
use rekindle_types::image_kind::ImageKind;

use crate::helpers;
use crate::output::{format, OutputMode};

/// Create a community and give it the picture in `icon`. The file is read
/// first, so a bad one creates nothing.
pub(super) async fn create(
    client: &DaemonClient,
    mode: OutputMode,
    request: lifecycle::CommunityCreate,
    icon: Option<&Path>,
) -> anyhow::Result<()> {
    let picture = icon.map(helpers::read_picture).transpose()?;
    let created = helpers::ask(client, request).await?;
    format::print_structured(&created, mode)?;
    if let Some((image, kind)) = picture {
        set_icon(client, created.anchor, image, kind)
            .await
            .context("the community was created, but its icon was not set")?;
    }
    Ok(())
}

/// Store the picture and make it the icon of the community `anchor`.
async fn set_icon(
    client: &DaemonClient,
    anchor: String,
    image: Vec<u8>,
    kind: ImageKind,
) -> anyhow::Result<()> {
    let community = anchor.clone();
    let icon_hash = helpers::ask(
        client,
        settings::CommunitySetAvatar {
            community,
            image,
            kind,
        },
    )
    .await?;
    helpers::ask(
        client,
        lifecycle::CommunityUpdateInfo {
            anchor,
            name: None,
            description: None,
            icon_hash: Some(icon_hash),
            banner_hash: None,
        },
    )
    .await
}
