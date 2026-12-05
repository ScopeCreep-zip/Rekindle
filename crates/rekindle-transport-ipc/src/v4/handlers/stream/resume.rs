//! STREAM_RESUME handler — evaluate resume request, reopen stream.

use std::collections::HashMap;
use std::sync::Arc;

use crate::v4::codec::header::StreamHeaderInfo;
use crate::v4::codec::stream::resume as codec;
use crate::v4::codec::stream::resume_deny as deny_codec;
use crate::v4::config::SessionConfig;
use crate::v4::handlers::stream::transfer::Inbound;
use crate::v4::handlers::HandlerError;
use crate::v4::stream::flow_control::CreditTracker;
use crate::v4::stream::resume::{evaluate_resume_request, ResumeDecision, ResumeDenialReason, ResumeRegistry};
use crate::v4::wire::failure::FailureCode;
use crate::v4::wire::frame_kind::StreamKind;
use crate::v4::wire::outbound::{OutboundFrame, Payload};

pub fn handle(
    inbound: &mut Inbound<'_>,
    stream_credits: &mut HashMap<u8, CreditTracker>,
    resume_registry: &ResumeRegistry,
    config: &Arc<SessionConfig>,
    header: &StreamHeaderInfo,
    payload: &[u8],
    session_seq: u64,
) -> Result<(), HandlerError> {
    let resume = codec::decode(payload)?;

    let decision = evaluate_resume_request(
        resume_registry, crate::v4::clock::now(), resume.transfer_id,
        resume.anchor_audit_link, resume.anchor_content_hash,
    );

    match decision {
        ResumeDecision::Accepted { from } => {
            inbound.begin(header.stream_id, resume.transfer_id, from, None, session_seq)?;
            stream_credits.insert(
                header.stream_id,
                CreditTracker::new(config.initial_stream_credit_chunks, config.initial_lane_credit_bytes),
            );
            Ok(())
        }
        ResumeDecision::Denied(reason) => {
            let outbound = &mut *inbound.outbound;
            let deny = deny_codec::StreamResumeDenyPayload {
                transfer_id: resume.transfer_id,
                reason_code: match &reason {
                    ResumeDenialReason::TransferIdUnknown => FailureCode::TransferIdUnknown,
                    ResumeDenialReason::ResumeWindowExpired => FailureCode::ResumeWindowExpired,
                    ResumeDenialReason::AuditAnchorMismatch => FailureCode::AuditAnchorMismatch,
                    ResumeDenialReason::ContentAnchorMismatch => FailureCode::ContentAnchorMismatch,
                },
            };
            outbound.push(OutboundFrame::Data {
                stream_id: header.stream_id,
                kind: StreamKind::ResumeDeny,
                chunk_index: 0,
                payload: Payload::write(|buf| deny_codec::encode(&deny, buf)),
            });
            Err(match reason {
                ResumeDenialReason::TransferIdUnknown => HandlerError::TransferIdUnknown(resume.transfer_id),
                ResumeDenialReason::ResumeWindowExpired => HandlerError::ResumeWindowExpired,
                ResumeDenialReason::AuditAnchorMismatch => HandlerError::AuditAnchorMismatch,
                ResumeDenialReason::ContentAnchorMismatch => HandlerError::ContentAnchorMismatch,
            })
        }
    }
}
