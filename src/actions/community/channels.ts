import { commands } from "../../ipc/commands";
import type { Channel } from "../../stores/community.store";
import { communityState, setCommunityState } from "../../stores/community.store";
import { getRecordEntry } from "../../stores/record-entry";
import { addToast } from "../../stores/toast.store";
import { refreshStageHandRaises } from "./shared";

export async function handleCreateChannel(
  communityId: string,
  name: string,
  channelType: string,
  categoryId?: string,
  parentVoiceChannelId?: string
): Promise<string> {
  try {
    const channelId = await commands.createChannel(
      communityId,
      name,
      channelType,
      categoryId,
      parentVoiceChannelId
    );
    // The Host merges our ChannelCreated and may publish `channelsChanged`
    // (the new channel in it) before this call answers (walk 18 (d): the
    // channel was listed twice); add it only when not yet listed.
    setCommunityState((draft) => {
      const chs = getRecordEntry(draft.communities, communityId).channels;
      getRecordEntry(draft.communities, communityId).channels = chs.some(
        (ch) => ch.id === channelId
      )
        ? chs
        : [
            ...chs,
            {
              id: channelId,
              name,
              type: channelType as Channel["type"],
              unreadCount: 0,
              categoryId,
              parentVoiceChannelId: parentVoiceChannelId ?? null,
            },
          ];
    });
    return channelId;
  } catch (e) {
    const msg = typeof e === "string" ? e : "Failed to create channel";
    console.error("Failed to create channel:", e);
    addToast(msg, "error");
    throw e;
  }
}

// Debounce active-channel publishing: a user scrubbing through channels
// shouldn't trigger a registry presence write per channel. Only the
// channel they settle on (~400ms) is announced to peers.
let activeChannelTimer: ReturnType<typeof setTimeout> | undefined;

function publishActiveChannel(communityId: string, channelId: string, kind: string): void {
  if (activeChannelTimer) clearTimeout(activeChannelTimer);
  activeChannelTimer = setTimeout(() => {
    commands.setActiveChannel(communityId, channelId, kind).catch((e) => {
      console.warn("Failed to publish active channel:", e);
    });
  }, 400);
}

/// Mark `channelId` read up to its latest loaded message. Also called
/// when the Host counts a message in the channel the user is viewing.
/// A marker names a stored message: with none loaded there is nothing to
/// mark (the Host refuses an empty id, IB2). Whether a mark was sent.
export function markChannelReadToLatest(communityId: string, channelId: string): boolean {
  const msgs = communityState.channelMessages[channelId];
  const lastMessageId = [...(msgs ?? [])].reverse().find((m) => m.serverMessageId)?.serverMessageId;
  if (!lastMessageId) return false;
  commands.markChannelRead(communityId, channelId, lastMessageId).catch((e) => {
    console.warn("Failed to mark channel read:", e);
  });
  return true;
}

export function handleSelectChannel(channelId: string): void {
  setCommunityState((draft) => {
    draft.activeChannel = channelId;
  });

  // Auto-mark-read: find the last message and send mark-read to the server
  const communityId = communityState.activeCommunity;
  if (communityId) {
    const community = communityState.communities[communityId];
    if (community) {
      const chIdx = community.channels.findIndex((ch) => ch.id === channelId);

      // Tell peers which channel we're focused on (debounced). Voice
      // join/leave publishes its own Voice location separately.
      if (chIdx >= 0) {
        const chType = community.channels[chIdx].type;
        const kind = chType === "voice" || chType === "stage" ? "voice" : "text";
        publishActiveChannel(communityId, channelId, kind);
      }

      // The Host zeroes its count and publishes `UnreadChanged`.
      markChannelReadToLatest(communityId, channelId);
    }
  }

  const activeCommunityId = communityState.activeCommunity;
  if (activeCommunityId) {
    void refreshStageHandRaises(activeCommunityId, channelId);
  }
}

/// Fetch unread counts from the backend and update the store.
export async function handleLoadUnreadCounts(communityId: string): Promise<void> {
  try {
    const counts = await commands.getUnreadCounts(communityId);
    const community = communityState.communities[communityId];
    if (community) {
      for (const { channelId, unreadCount } of counts) {
        const chIdx = community.channels.findIndex((ch) => ch.id === channelId);
        if (chIdx >= 0) {
          setCommunityState((draft) => {
            getRecordEntry(draft.communities, communityId).channels[chIdx].unreadCount =
              unreadCount;
          });
        }
      }
    }
  } catch (e) {
    console.error("Failed to load unread counts:", e);
  }
}

export async function handleDeleteChannel(communityId: string, channelId: string): Promise<void> {
  try {
    await commands.deleteChannel(communityId, channelId);
    setCommunityState((draft) => {
      const chs = getRecordEntry(draft.communities, communityId).channels;
      getRecordEntry(draft.communities, communityId).channels = chs.filter(
        (ch) => ch.id !== channelId
      );
    });
    // If the deleted channel was selected, clear selection
    if (communityState.activeChannel === channelId) {
      setCommunityState((draft) => {
        draft.activeChannel = null;
      });
    }
  } catch (e) {
    console.error("Failed to delete channel:", e);
    addToast("Failed to delete channel", "error");
  }
}

export async function handleRenameChannel(
  communityId: string,
  channelId: string,
  newName: string
): Promise<void> {
  try {
    await commands.renameChannel(communityId, channelId, newName);
    setCommunityState((draft) => {
      for (const row of getRecordEntry(draft["communities"], communityId)["channels"].filter(
        (ch) => ch.id === channelId
      )) {
        row["name"] = newName;
      }
    });
  } catch (e) {
    console.error("Failed to rename channel:", e);
    addToast("Failed to rename channel", "error");
  }
}

export async function handleCreateCategory(communityId: string, name: string): Promise<void> {
  try {
    const { categoryId } = await commands.createCategory(communityId, name);
    const community = communityState.communities[communityId];
    if (community) {
      const maxSortOrder = community.categories.reduce(
        (max, cat) => Math.max(max, cat.sortOrder),
        -1
      );
      setCommunityState((draft) => {
        const cats = getRecordEntry(draft.communities, communityId).categories;
        getRecordEntry(draft.communities, communityId).categories = [
          ...cats,
          { id: categoryId, name, sortOrder: maxSortOrder + 1 },
        ];
      });
    }
  } catch (e) {
    console.error("Failed to create category:", e);
    addToast("Failed to create category", "error");
  }
}

export async function handleDeleteCategory(communityId: string, categoryId: string): Promise<void> {
  try {
    await commands.deleteCategory(communityId, categoryId);
    setCommunityState((draft) => {
      const cats = getRecordEntry(draft.communities, communityId).categories;
      getRecordEntry(draft.communities, communityId).categories = cats.filter(
        (cat) => cat.id !== categoryId
      );
    });
    // Unset categoryId on channels that belonged to this category
    setCommunityState((draft) => {
      const chs = getRecordEntry(draft.communities, communityId).channels;
      getRecordEntry(draft.communities, communityId).channels = chs.map((ch) =>
        ch.categoryId === categoryId ? { ...ch, categoryId: undefined } : ch
      );
    });
  } catch (e) {
    console.error("Failed to delete category:", e);
    addToast("Failed to delete category", "error");
  }
}

export async function handleRenameCategory(
  communityId: string,
  categoryId: string,
  newName: string
): Promise<void> {
  try {
    await commands.renameCategory(communityId, categoryId, newName);
    setCommunityState((draft) => {
      for (const row of getRecordEntry(draft["communities"], communityId)["categories"].filter(
        (cat) => cat.id === categoryId
      )) {
        row["name"] = newName;
      }
    });
  } catch (e) {
    console.error("Failed to rename category:", e);
    addToast("Failed to rename category", "error");
  }
}

export async function handleMoveChannel(
  communityId: string,
  channelId: string,
  categoryId: string | null
): Promise<void> {
  try {
    await commands.moveChannel(communityId, channelId, categoryId);
    setCommunityState((draft) => {
      for (const row of getRecordEntry(draft["communities"], communityId)["channels"].filter(
        (ch) => ch.id === channelId
      )) {
        row["categoryId"] = categoryId ?? undefined;
      }
    });
  } catch (e) {
    console.error("Failed to move channel:", e);
    addToast("Failed to move channel", "error");
  }
}

export async function handleSetChannelTopic(
  communityId: string,
  channelId: string,
  topic: string
): Promise<void> {
  try {
    await commands.setChannelTopic(communityId, channelId, topic);
    setCommunityState((draft) => {
      for (const row of getRecordEntry(draft["communities"], communityId)["channels"].filter(
        (ch) => ch.id === channelId
      )) {
        row["topic"] = topic;
      }
    });
  } catch (e) {
    console.error("Failed to set channel topic:", e);
    addToast("Failed to set channel topic", "error");
  }
}

export async function handleSetChannelForumTags(
  communityId: string,
  channelId: string,
  forumTags: string[]
): Promise<void> {
  try {
    await commands.setChannelForumTags(communityId, channelId, forumTags);
    setCommunityState((draft) => {
      for (const row of getRecordEntry(draft["communities"], communityId)["channels"].filter(
        (ch) => ch.id === channelId
      )) {
        row["forumTags"] = forumTags.length > 0 ? forumTags : undefined;
      }
    });
  } catch (e) {
    console.error("Failed to set forum tags:", e);
    addToast("Failed to set forum tags", "error");
  }
}

export async function handleReorderChannels(
  communityId: string,
  channelIds: string[]
): Promise<void> {
  try {
    await commands.reorderChannels(communityId, channelIds);
    // Optimistic update — reorder channels to match the specified order
    setCommunityState((draft) => {
      const chs = getRecordEntry(draft.communities, communityId).channels;
      getRecordEntry(draft.communities, communityId).channels = (() => {
        const ordered: typeof chs = [];
        for (const id of channelIds) {
          const ch = chs.find((c) => c.id === id);
          if (ch) ordered.push(ch);
        }
        // Append any channels not in the reorder list (shouldn't happen, but safe)
        for (const ch of chs) {
          if (!channelIds.includes(ch.id)) ordered.push(ch);
        }
        return ordered;
      })();
    });
  } catch (e) {
    console.error("Failed to reorder channels:", e);
    addToast("Failed to reorder channels", "error");
  }
}

export async function handleReorderCategories(
  communityId: string,
  categoryIds: string[]
): Promise<void> {
  try {
    await commands.reorderCategories(communityId, categoryIds);
    // Optimistic update — reassign sortOrder based on new ordering
    setCommunityState((draft) => {
      const cats = getRecordEntry(draft.communities, communityId).categories;
      getRecordEntry(draft.communities, communityId).categories = cats
        .map((cat) => {
          const newOrder = categoryIds.indexOf(cat.id);
          return newOrder >= 0 ? { ...cat, sortOrder: newOrder } : cat;
        })
        .sort((a, b) => a.sortOrder - b.sortOrder);
    });
  } catch (e) {
    console.error("Failed to reorder categories:", e);
    addToast("Failed to reorder categories", "error");
  }
}

export async function handleSetSlowmode(
  communityId: string,
  channelId: string,
  seconds: number
): Promise<void> {
  try {
    await commands.setSlowmode(communityId, channelId, seconds);
    // Optimistic update
    const community = communityState.communities[communityId];
    if (community) {
      const idx = community.channels.findIndex((ch) => ch.id === channelId);
      if (idx >= 0) {
        setCommunityState((draft) => {
          getRecordEntry(draft.communities, communityId).channels[idx].slowmodeSeconds =
            seconds || undefined;
        });
      }
    }
  } catch (e) {
    console.error("Failed to set slowmode:", e);
    addToast("Failed to set slowmode", "error");
  }
}
