//! The custom emoji and stickers (plan E3.1), carried as `CommunityRequest::Expressions`.

use rekindle_types::dto::community::ExpressionInfo;

use crate::protocol::request::{domain, redacted, request};
use crate::protocol::AgentCapability;

request! {
    /// Upload a custom emoji (`MANAGE_EXPRESSIONS`): `kind` is what the
    /// picker declared, and the picture is decoded as that kind only.
    EmojiUpload {
        community: String,
        name: String,
        bytes: Vec<u8>,
        kind: rekindle_types::image_kind::ImageKind,
    },
    "EmojiUpload", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => String
}

request! {
    /// Upload a custom sticker (`MANAGE_EXPRESSIONS`).
    StickerUpload {
        community: String,
        name: String,
        bytes: Vec<u8>,
        kind: rekindle_types::image_kind::ImageKind,
        tags: Vec<String>,
    },
    "StickerUpload", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => String
}

request! {
    /// Delete a custom expression (`MANAGE_EXPRESSIONS`).
    #[derive(Debug)]
    ExpressionDelete {
        community: String,
        expression_id: String,
    },
    "ExpressionDelete", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// The community's expressions, with the cached pictures inline.
    #[derive(Debug)]
    Expressions { community: String },
    "Expressions", Query, Authenticated, Some(AgentCapability::CommunitiesRead)
        => Vec<ExpressionInfo>
}

// An expression's name and tags are a member's own words; its picture is long.
redacted!(
    EmojiUpload { community, kind; name, bytes },
    StickerUpload { community, kind; name, bytes, tags },
);

domain! {
    /// A custom emoji and stickers request.
    ExpressionRequest in Community::Expressions {
        EmojiUpload,
        StickerUpload,
        ExpressionDelete,
        Expressions,
    }
}
