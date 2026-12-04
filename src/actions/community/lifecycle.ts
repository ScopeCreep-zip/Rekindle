import { onCommunityListed } from "../../handlers/community/community_listed";
import { commands } from "../../ipc/commands";
import { isCancelled } from "../../ipc/commands/dto";
import { asImageKind } from "../../ipc/commands/system";
import {
  communityState,
  dropCommunity,
  markMembersFailed,
  setCommunityMembers,
  setCommunityState,
} from "../../stores/community.store";
import { getRecordEntry } from "../../stores/record-entry";
import { addToast } from "../../stores/toast.store";
import { errorMessage } from "../../utils/error";
import {
  transformAutoModRule,
  transformExpression,
  transformMember,
} from "../../utils/transformers";
import { handleLoadUnreadCounts } from "./channels";

/// Create a community. A refused create (a cancelled review, a node not
/// yet attached) rejects with the Host's error, so the form that asked
/// stays open and shows why (walk row B60). The community's row is not
/// added here: the Host publishes its arrival (`MetadataChanged`, from
/// `origin::seed_community`'s `CommunityCreated`) to every window, and the
/// window that asked lists it from that event as any other does (lead
/// decision (41): one path for community rows).
export async function handleCreateCommunity(name: string): Promise<void> {
  await commands.createCommunity(name);
}

/// Join a community from its invite link. The backend parses and
/// validates the link; the joined community's row arrives from the Host's
/// event (decision (41)), and this selects it once it is listed.
export async function handleJoinCommunity(inviteUrl: string): Promise<void> {
  try {
    const communityId = await commands.joinCommunity(inviteUrl);
    loadJoinedCommunity(communityId);
  } catch (e) {
    // Surface the backend's specific error string (banned / full / invalid invite / Stronghold locked /
    // a timed-out join phase / etc.) rather than swallowing it as a generic "Failed to join community" —
    // the user can't act on a message that hides the cause. Re-throw so the join modal stays open and
    // shows the failure inline next to the dial-in stepper's failed phase.
    console.error("Failed to join community:", e);
    const msg = errorMessage(e);
    addToast(msg, "error");
    throw e instanceof Error ? e : new Error(msg);
  }
}

/// A community the backend has just joined: announce it and select it
/// once its row is listed. The row comes only from the Host's
/// `MetadataChanged` (`HostGovernance::join`'s `CommunityJoined`) or
/// hydration, never from this reply (decision (41)).
function loadJoinedCommunity(communityId: string): void {
  addToast("Joined community!", "success");
  onCommunityListed(communityId, () => handleSelectCommunity(communityId));
}

export function handleSelectCommunity(communityId: string): void {
  setCommunityState((draft) => {
    draft.activeCommunity = communityId;
  });
  // Fetch members for the selected community
  commands
    .getCommunityMembers(communityId)
    .then((members) => {
      setCommunityMembers(communityId, members.map(transformMember));
    })
    .catch((e) => {
      console.error("Failed to load community members:", e);
      addToast("Failed to load members", "error");
      markMembersFailed(communityId, errorMessage(e));
    });
  // Refresh community details to ensure myPseudonymKey, roles, categories, and mekGeneration are current
  commands
    .getCommunityDetails()
    .then((details) => {
      const detail = details.find((c) => c.id === communityId);
      if (detail) {
        setCommunityState((draft) => {
          getRecordEntry(draft.communities, communityId).myPseudonymKey =
            detail.myPseudonymKey ?? null;
        });
        setCommunityState((draft) => {
          getRecordEntry(draft.communities, communityId).mekGeneration = detail.mekGeneration ?? 0;
        });
        setCommunityState((draft) => {
          getRecordEntry(draft.communities, communityId).myRoleIds = detail.myRoleIds;
        });
        setCommunityState((draft) => {
          getRecordEntry(draft.communities, communityId).myPermissions = detail.myPermissions;
        });
        setCommunityState((draft) => {
          getRecordEntry(draft.communities, communityId).myChannelPermissions =
            detail.myChannelPermissions;
        });
        setCommunityState((draft) => {
          getRecordEntry(draft.communities, communityId).roles = detail.roles ?? [];
        });
        setCommunityState((draft) => {
          getRecordEntry(draft.communities, communityId).description = detail.description ?? null;
        });
        setCommunityState((draft) => {
          getRecordEntry(draft.communities, communityId).categories = detail.categories ?? [];
        });
      }
    })
    .catch((e) => {
      console.error("Failed to refresh community details:", e);
      addToast("Failed to refresh community", "error");
    });
  void handleLoadExpressions(communityId);
  // Fetch unread counts for all channels in this community
  handleLoadUnreadCounts(communityId);
}

export async function handleLoadExpressions(communityId: string): Promise<void> {
  try {
    const expressions = await commands.listExpressions(communityId);
    setCommunityState((draft) => {
      getRecordEntry(draft.communities, communityId).expressions =
        expressions.map(transformExpression);
    });
  } catch (e) {
    console.error("Failed to load expressions:", e);
  }
}

export async function handleLoadAutoModRules(communityId: string): Promise<void> {
  try {
    const rules = await commands.listAutoModRules(communityId);
    setCommunityState((draft) => {
      getRecordEntry(draft.communities, communityId).automodRules = rules.map(transformAutoModRule);
    });
  } catch (e) {
    console.error("Failed to load automod rules:", e);
  }
}

// Architecture §32 Phase 5 Week 15 — resolve `iconHash` and
// `bannerHash` to `data:image/webp;base64,...` URLs and cache them on
// the community store. The icon is rendered in
// `CommunityListCompact.tsx` and `CommunityWindow` headers; resolving
// once on hydration avoids re-fetching the base64 on every render.
// The setter (`set_community_avatar`) returns a hash that the caller
// can pass to `updateCommunityInfo` — when the new hash arrives via
// the `communityUpdated` event we'll re-resolve on demand.
export async function handleResolveCommunityImageDataUrls(communityId: string): Promise<void> {
  const community = communityState.communities[communityId];
  if (!community) return;

  const iconHash = community.iconHash ?? null;
  const bannerHash = community.bannerHash ?? null;

  if (iconHash) {
    try {
      const url = await commands.getCommunityAvatarDataUrl(communityId, iconHash);
      setCommunityState((draft) => {
        getRecordEntry(draft.communities, communityId).iconDataUrl = url ?? null;
      });
    } catch (e) {
      console.error(`Failed to resolve community icon for ${communityId}:`, e);
      setCommunityState((draft) => {
        getRecordEntry(draft.communities, communityId).iconDataUrl = null;
      });
    }
  } else {
    setCommunityState((draft) => {
      getRecordEntry(draft.communities, communityId).iconDataUrl = null;
    });
  }

  if (bannerHash) {
    try {
      const url = await commands.getCommunityAvatarDataUrl(communityId, bannerHash);
      setCommunityState((draft) => {
        getRecordEntry(draft.communities, communityId).bannerDataUrl = url ?? null;
      });
    } catch (e) {
      console.error(`Failed to resolve community banner for ${communityId}:`, e);
      setCommunityState((draft) => {
        getRecordEntry(draft.communities, communityId).bannerDataUrl = null;
      });
    }
  } else {
    setCommunityState((draft) => {
      getRecordEntry(draft.communities, communityId).bannerDataUrl = null;
    });
  }
}

export async function handleSetAutoModRule(
  communityId: string,
  rule: {
    ruleId?: string | null;
    name: string;
    enabled: boolean;
    keywords: string[];
    regexPatterns: string[];
    action: "blockLocally" | "blurContent" | "alertModerators";
  }
): Promise<void> {
  try {
    await commands.setAutoModRule(
      communityId,
      rule.ruleId ?? null,
      rule.name,
      rule.enabled,
      rule.keywords,
      rule.regexPatterns,
      rule.action
    );
    await handleLoadAutoModRules(communityId);
  } catch (e) {
    console.error("Failed to save automod rule:", e);
    addToast("Failed to save AutoMod rule", "error");
    throw e;
  }
}

export async function handleDeleteAutoModRule(communityId: string, ruleId: string): Promise<void> {
  try {
    await commands.deleteAutoModRule(communityId, ruleId);
    await handleLoadAutoModRules(communityId);
  } catch (e) {
    console.error("Failed to delete automod rule:", e);
    addToast("Failed to delete AutoMod rule", "error");
    throw e;
  }
}

export async function handleUploadEmoji(
  communityId: string,
  name: string,
  bytes: number[],
  mime: string
): Promise<string | null> {
  const kind = asImageKind(mime);
  if (!kind) {
    addToast("That picture can't be used: choose a PNG, JPEG, or GIF.", "error");
    return null;
  }
  try {
    const expressionId = await commands.uploadEmoji(communityId, name, bytes, kind);
    await handleLoadExpressions(communityId);
    addToast("Emoji uploaded", "success");
    return expressionId;
  } catch (e) {
    const msg = typeof e === "string" ? e : "Failed to upload emoji";
    console.error("Failed to upload emoji:", e);
    addToast(msg, "error");
    return null;
  }
}

// Architecture §18.2 — sticker upload (Lost Cargo, eager-cached).
export async function handleUploadSticker(
  communityId: string,
  name: string,
  bytes: number[],
  mime: string,
  tags?: string[]
): Promise<string | null> {
  const kind = asImageKind(mime);
  if (!kind) {
    addToast("That picture can't be used: choose a PNG, JPEG, or GIF.", "error");
    return null;
  }
  try {
    const expressionId = await commands.uploadSticker(communityId, name, bytes, kind, tags);
    await handleLoadExpressions(communityId);
    addToast("Sticker uploaded", "success");
    return expressionId;
  } catch (e) {
    const msg = typeof e === "string" ? e : "Failed to upload sticker";
    console.error("Failed to upload sticker:", e);
    addToast(msg, "error");
    return null;
  }
}

// Architecture §18.3 — soundboard sound upload. Caller supplies
// duration measured by `decodeAudioData`, volume in 0.0..=1.0 and
// optional emoji glyph; backend rejects clips longer than 5 s.
export async function handleUploadSoundboardSound(
  communityId: string,
  name: string,
  bytes: number[],
  durationSeconds: number,
  volume: number,
  emoji?: string,
  tags?: string[]
): Promise<string | null> {
  try {
    const expressionId = await commands.uploadSoundboardSound(
      communityId,
      name,
      bytes,
      durationSeconds,
      volume,
      emoji,
      tags
    );
    await handleLoadExpressions(communityId);
    addToast("Soundboard sound uploaded", "success");
    return expressionId;
  } catch (e) {
    const msg = typeof e === "string" ? e : "Failed to upload sound";
    console.error("Failed to upload soundboard sound:", e);
    addToast(msg, "error");
    return null;
  }
}

// Architecture §10.9 — trigger soundboard playback in the active
// voice channel. Receivers fetch the cached audio and play locally.
export async function handlePlaySoundboard(
  communityId: string,
  channelId: string,
  expressionId: string
): Promise<void> {
  try {
    await commands.playSoundboard(communityId, channelId, expressionId);
  } catch (e) {
    console.error("Failed to play soundboard sound:", e);
    addToast("Failed to play sound", "error");
  }
}

export async function handleLeaveCommunity(communityId: string): Promise<void> {
  try {
    await commands.leaveCommunity(communityId);
    dropCommunity(communityId);
  } catch (e) {
    // The Host's refusal in its words (a review cancelled is no error).
    if (isCancelled(e)) return;
    addToast(errorMessage(e), "error");
  }
}
