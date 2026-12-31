//! A community's custom emoji and stickers (plan E3.1 E3c), on both hosts:
//! the channel pipeline (`rekindle_channel::expressions`) over the Host's
//! channel adapter, whose pictures live in the Host's chunk caches.

use std::future::{ready, Future};

use rekindle_channel::deps::ExpressionView;
use rekindle_ipc::protocol::community::expressions::{
    EmojiUpload, ExpressionDelete, Expressions, StickerUpload,
};
use rekindle_ipc::protocol::{Answer, Handle};
use rekindle_types::dto::community::ExpressionInfo;

use super::Communities;
use crate::host::adapters::channel::refusal;

fn info(view: ExpressionView) -> ExpressionInfo {
    ExpressionInfo {
        expression_id: view.expression_id,
        name: view.name,
        kind: view.kind,
        content_hash: view.content_hash,
        inline_data_url: view.inline_data_url,
        media_type: view.media_type,
        animated: view.animated,
        tags: view.tags,
        sound_meta: view.sound_meta,
        creator_pseudonym: view.creator_pseudonym,
        created_at: view.created_at,
        available_to_peers: view.available_to_peers,
    }
}

impl Handle<EmojiUpload> for Communities<'_> {
    async fn handle(&self, r: EmojiUpload) -> Answer<EmojiUpload> {
        let community = self.anchor(&r.community)?;
        rekindle_channel::upload_emoji(&self.channel(), &community, &r.name, r.bytes, r.kind)
            .await
            .map_err(|e| refusal(&e, "upload emoji"))
    }
}

impl Handle<StickerUpload> for Communities<'_> {
    async fn handle(&self, r: StickerUpload) -> Answer<StickerUpload> {
        let community = self.anchor(&r.community)?;
        rekindle_channel::upload_sticker(
            &self.channel(),
            &community,
            &r.name,
            r.bytes,
            r.kind,
            r.tags,
        )
        .await
        .map_err(|e| refusal(&e, "upload sticker"))
    }
}

impl Handle<ExpressionDelete> for Communities<'_> {
    async fn handle(&self, r: ExpressionDelete) -> Answer<ExpressionDelete> {
        let community = self.anchor(&r.community)?;
        rekindle_channel::delete_expression(&self.channel(), &community, &r.expression_id)
            .await
            .map_err(|e| refusal(&e, "delete expression"))
    }
}

impl Handle<Expressions> for Communities<'_> {
    fn handle(&self, r: Expressions) -> impl Future<Output = Answer<Expressions>> + Send {
        ready(self.anchor(&r.community).and_then(|community| {
            rekindle_channel::list_expressions(&self.channel(), &community)
                .map(|views| views.into_iter().map(info).collect())
                .map_err(|e| refusal(&e, "expressions"))
        }))
    }
}
