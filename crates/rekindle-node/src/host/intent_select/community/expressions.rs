//! The selection of a expression request (plans D3.3, E3.1).

use rekindle_ipc::protocol::community::expressions;

use super::{community, DaemonContext, ExpressionRequest, Refusal, Selection, Subject};

/// `selection` for the expression requests.
pub(super) fn selection(
    ctx: &DaemonContext,
    request: &ExpressionRequest,
    s: &mut Selection,
) -> Result<(), Refusal> {
    match request {
        ExpressionRequest::EmojiUpload(expressions::EmojiUpload {
            community: target, ..
        })
        | ExpressionRequest::StickerUpload(expressions::StickerUpload {
            community: target, ..
        })
        | ExpressionRequest::ExpressionDelete(expressions::ExpressionDelete {
            community: target,
            ..
        }) => {
            let (id, name) = community(ctx, target)?;

            s.subject = Subject::Community { id, name };
        }
        ExpressionRequest::Expressions(_) => {}
    }
    Ok(())
}
