//! Content hashers for governance-state-change and social (reactions,
//! pins, threads, events, game servers) subscription events.

use rekindle_types::subscription_events::{GovernanceEvent, OpPublicationState, SocialEvent};

pub(super) fn hash_governance(h: &mut blake3::Hasher, g: &GovernanceEvent) {
    // Community first, since every variant has one.
    h.update(g.community().as_bytes());
    h.update(b"|");
    match g {
        // The payload variants hash their *contents*, not just the
        // community: two role-table changes in a row are two events,
        // and hashing the community alone would dedup the second away
        // and leave the UI on the stale table.
        GovernanceEvent::MetadataChanged {
            name,
            description,
            icon_hash,
            banner_hash,
            ..
        } => {
            h.update(b"meta|");
            for field in [name, description, icon_hash, banner_hash] {
                h.update(field.as_deref().unwrap_or("\u{0}").as_bytes());
                h.update(b"|");
            }
        }
        GovernanceEvent::ChannelsChanged {
            channels,
            categories,
            ..
        } => {
            h.update(b"channels|");
            for c in channels {
                h.update(c.id.as_bytes());
                h.update(c.name.as_bytes());
                h.update(&c.sort_order.to_le_bytes());
                h.update(&c.slowmode_seconds.unwrap_or(u32::MAX).to_le_bytes());
                h.update(b",");
            }
            h.update(b"|");
            for c in categories {
                h.update(c.id.as_bytes());
                h.update(c.name.as_bytes());
                h.update(&c.sort_order.to_le_bytes());
                h.update(b",");
            }
        }
        GovernanceEvent::RolesChanged { roles, .. } => {
            h.update(b"roles|");
            for r in roles {
                h.update(r.id.as_bytes());
                h.update(r.name.as_bytes());
                h.update(&r.permissions.to_le_bytes());
                h.update(&r.position.to_le_bytes());
                h.update(&[
                    u8::from(r.hoist),
                    u8::from(r.mentionable),
                    u8::from(r.self_assignable),
                ]);
                h.update(r.exclusion_group.as_deref().unwrap_or("").as_bytes());
                h.update(b",");
            }
        }
        GovernanceEvent::SegmentsChanged { segments, .. } => {
            h.update(b"segments|");
            for s in segments {
                h.update(&s.segment_index.to_le_bytes());
                h.update(s.registry_key.as_bytes());
                h.update(s.anchor.as_bytes());
                h.update(&s.slot_range_start.to_le_bytes());
                h.update(&s.slot_range_end.to_le_bytes());
                h.update(b",");
            }
        }
        GovernanceEvent::BansChanged { .. } => {
            h.update(b"bans");
        }
        GovernanceEvent::ExpressionsChanged { .. } => {
            h.update(b"expressions");
        }
        // The full held list: each change is a new event.
        GovernanceEvent::CatchUp {
            catching_up,
            pending,
            device_re_enrol,
            ..
        } => {
            h.update(b"catch_up|");
            h.update(device_re_enrol.label.as_bytes());
            h.update(b"|");
            h.update(device_re_enrol.status_text.as_bytes());
            if let Some(reason) = &device_re_enrol.disabled_reason {
                h.update(b"|");
                h.update(reason.as_bytes());
            }
            h.update(&[u8::from(*catching_up)]);
            for op in pending {
                h.update(b"|");
                h.update(op.op_id.as_bytes());
                h.update(b"|");
                h.update(op.label.as_bytes());
                h.update(match op.state {
                    rekindle_types::display_catch_up::PendingGovState::CatchingUp => b"|c",
                    rekindle_types::display_catch_up::PendingGovState::Signing => b"|s",
                });
            }
        }
        // Every field: a status that changed is a new event.
        GovernanceEvent::KeyStatus { status, .. } => {
            h.update(b"key_status|");
            h.update(format!("{status:?}").as_bytes());
        }
        GovernanceEvent::OpPublication { op, state, .. } => {
            h.update(b"op_publication|");
            h.update(op.as_bytes());
            match state {
                OpPublicationState::Pending => h.update(b"|pending"),
                OpPublicationState::Landed => h.update(b"|landed"),
                OpPublicationState::Failed(reason) => {
                    h.update(b"|failed|");
                    h.update(reason.as_bytes())
                }
            };
        }
        GovernanceEvent::InviteCreated { code_hash, .. } => {
            h.update(b"invite_new|");
            h.update(code_hash.as_bytes());
        }
        GovernanceEvent::InviteUsed {
            code_hash, uses, ..
        } => {
            // The use count is part of the identity: consecutive
            // redemptions of one invite are distinct events.
            h.update(b"invite_used|");
            h.update(code_hash.as_bytes());
            h.update(b"|");
            h.update(&uses.to_le_bytes());
        }
        GovernanceEvent::InviteRevoked { code_hash, .. } => {
            h.update(b"invite_rev|");
            h.update(code_hash.as_bytes());
        }
        GovernanceEvent::InviteJoinInboxChanged { invite_id, .. } => {
            h.update(b"invite_join_inbox|");
            h.update(invite_id.as_bytes());
        }
        GovernanceEvent::InviteExpired { code_hash, .. } => {
            h.update(b"invite_exp|");
            h.update(code_hash.as_bytes());
        }
        GovernanceEvent::GovernanceRebuilt { .. } => {
            h.update(b"rebuilt");
        }
        // One per op: the op names it, the reason and cause fixed with it.
        GovernanceEvent::GovernanceOpQuarantined { op, .. } => {
            h.update(b"quarantined|");
            h.update(op.as_bytes());
        }
        // One per backfill: the hint's checkpoint names it.
        GovernanceEvent::CheckpointSnapshotMismatch { height, digest, .. } => {
            h.update(b"false_snapshot|");
            h.update(&height.to_le_bytes());
            h.update(digest.as_bytes());
        }
        // One per link request: its op hash names it.
        GovernanceEvent::SuccessorLinkRequested {
            community, request, ..
        } => {
            h.update(b"link_request|");
            h.update(community.as_bytes());
            h.update(b"|");
            h.update(request.as_bytes());
        }
        // One per successor op: its new anchor and signer name it.
        GovernanceEvent::CommunitySuccessorOffered {
            community,
            new_anchor,
            signer,
            ..
        } => {
            h.update(b"successor|");
            h.update(community.as_bytes());
            h.update(b"|");
            h.update(new_anchor.as_bytes());
            h.update(b"|");
            h.update(signer.as_bytes());
        }
        GovernanceEvent::ChannelPermissionsChanged { community, channel } => {
            h.update(b"perms|");
            h.update(community.as_bytes());
            h.update(b"|");
            h.update(channel.as_bytes());
        }
        GovernanceEvent::EffectivePermissionsChanged {
            community,
            member,
            denied,
        } => {
            h.update(b"effective_perms|");
            h.update(community.as_bytes());
            h.update(b"|");
            h.update(member.as_bytes());
            // Two changes for one member with different verdicts are two
            // events, never one deduplicated away.
            for (cap, reason) in denied {
                h.update(b"|");
                h.update(format!("{cap:?}").as_bytes());
                h.update(b"=");
                h.update(reason.as_bytes());
            }
        }
    }
}

pub(super) fn hash_social(h: &mut blake3::Hasher, s: &SocialEvent) {
    match s {
        SocialEvent::ReactionAdded {
            community,
            channel,
            message_id,
            emoji,
            reactor_pseudonym,
        } => {
            h.update(b"rxn+|");
            h.update(community.as_bytes());
            h.update(b"|");
            h.update(channel.as_bytes());
            h.update(b"|");
            h.update(message_id.as_bytes());
            h.update(b"|");
            h.update(emoji.as_bytes());
            h.update(b"|");
            h.update(reactor_pseudonym.as_bytes());
        }
        SocialEvent::ReactionRemoved {
            community,
            channel,
            message_id,
            emoji,
            reactor_pseudonym,
        } => {
            h.update(b"rxn-|");
            h.update(community.as_bytes());
            h.update(b"|");
            h.update(channel.as_bytes());
            h.update(b"|");
            h.update(message_id.as_bytes());
            h.update(b"|");
            h.update(emoji.as_bytes());
            h.update(b"|");
            h.update(reactor_pseudonym.as_bytes());
        }
        SocialEvent::MessagePinned {
            community,
            channel,
            message_id,
            pinned_by,
        } => {
            h.update(b"pin+|");
            h.update(community.as_bytes());
            h.update(b"|");
            h.update(channel.as_bytes());
            h.update(b"|");
            h.update(message_id.as_bytes());
            h.update(b"|");
            h.update(pinned_by.as_bytes());
        }
        SocialEvent::MessageUnpinned {
            community,
            channel,
            message_id,
        } => {
            h.update(b"pin-|");
            h.update(community.as_bytes());
            h.update(b"|");
            h.update(channel.as_bytes());
            h.update(b"|");
            h.update(message_id.as_bytes());
        }
        SocialEvent::PollChanged {
            community,
            channel,
            poll_id,
        } => {
            h.update(b"poll|");
            h.update(community.as_bytes());
            h.update(b"|");
            h.update(channel.as_bytes());
            h.update(b"|");
            h.update(poll_id.as_bytes());
        }
        SocialEvent::ThreadCreated { community, thread } => {
            h.update(b"thread+|");
            h.update(community.as_bytes());
            h.update(b"|");
            h.update(thread.id.as_bytes());
        }
        SocialEvent::ThreadMessagePosted {
            community,
            thread_id,
            message_id,
            ..
        } => {
            h.update(b"thread_msg|");
            h.update(community.as_bytes());
            h.update(b"|");
            h.update(thread_id.as_bytes());
            h.update(b"|");
            h.update(message_id.as_bytes());
        }
        SocialEvent::ThreadArchiveChanged {
            community,
            thread_id,
            archived,
        } => {
            h.update(b"thread_arc|");
            h.update(community.as_bytes());
            h.update(b"|");
            h.update(thread_id.as_bytes());
            h.update(b"|");
            h.update(&[u8::from(*archived)]);
        }
        SocialEvent::EventCreated { community, event } => {
            h.update(b"event+|");
            h.update(community.as_bytes());
            h.update(b"|");
            h.update(event.id.as_bytes());
        }
        SocialEvent::EventUpdated { community, event } => {
            // The edited fields are part of the identity: two edits to
            // one event are two events, and hashing the id alone would
            // dedup the second away and leave the UI on the first.
            // `EventInfo` has no revision counter, so the mutable
            // fields stand in for one.
            h.update(b"event~|");
            h.update(event.title.as_bytes());
            h.update(b"|");
            h.update(event.description.as_bytes());
            h.update(b"|");
            h.update(&event.start_time.to_le_bytes());
            h.update(b"|");
            h.update(&event.end_time.unwrap_or(0).to_le_bytes());
            h.update(b"|");
            h.update(event.status.as_bytes());
            h.update(b"|");
            h.update(community.as_bytes());
            h.update(b"|");
            h.update(event.id.as_bytes());
        }
        SocialEvent::EventDeleted {
            community,
            event_id,
        } => {
            h.update(b"event-|");
            h.update(community.as_bytes());
            h.update(b"|");
            h.update(event_id.as_bytes());
        }
        SocialEvent::EventRsvpChanged {
            community,
            event_id,
            pseudonym,
            rsvp_status,
        } => {
            h.update(b"rsvp|");
            h.update(community.as_bytes());
            h.update(b"|");
            h.update(event_id.as_bytes());
            h.update(b"|");
            h.update(pseudonym.as_bytes());
            h.update(b"|");
            h.update(rsvp_status.as_bytes());
        }
        SocialEvent::EventReminder {
            community,
            event_id,
            minutes_until_start,
            ..
        } => {
            h.update(b"remind|");
            h.update(community.as_bytes());
            h.update(b"|");
            h.update(event_id.as_bytes());
            h.update(b"|");
            h.update(&minutes_until_start.to_le_bytes());
        }
        SocialEvent::GameServerAdded { community, server } => {
            h.update(b"game+|");
            h.update(community.as_bytes());
            h.update(b"|");
            h.update(server.id.as_bytes());
        }
        SocialEvent::GameServerRemoved {
            community,
            server_id,
        } => {
            h.update(b"game-|");
            h.update(community.as_bytes());
            h.update(b"|");
            h.update(server_id.as_bytes());
        }
    }
}
