import { batch } from "solid-js";
import { commands } from "../../ipc/commands";
import { isCommandError } from "../../ipc/commands/dto";
import { eventAfter, readMark } from "../../stores/admission_events.store";
import { clearBulkSelection } from "../../stores/chat.store";
import { communityState, setCommunityState } from "../../stores/community.store";
import { addToast } from "../../stores/toast.store";
import { afterDraftReports, sendDraftReport } from "../../utils/draft_reports";
import { errorMessage } from "../../utils/error";
import { mergeRead } from "../../utils/message_merge";
import { transformMessages } from "../../utils/transformers";

export async function handleSendChannelMessage(
  channelId: string,
  body: string,
  replyToId?: string
): Promise<void> {
  if (!body.trim()) return;
  // Our post is rendered from the Host's `New`, published at its local
  // commit before any network send (plan CP1): the window inserts nothing
  // here, and the row's state is the Host's (`ChannelSendStatus`, and the
  // send's own answer by message id).
  try {
    const result = await afterDraftReports(`channel:${channelId}`, () =>
      commands.sendChannelMessage(channelId, body.trim(), replyToId)
    );
    const status = result.status;
    setCommunityState("channelMessages", channelId, (msgs) =>
      (msgs ?? []).map((m) => (m.serverMessageId === result.messageId ? { ...m, status } : m))
    );
    if (result.status === "queued") {
      addToast("Message queued: it will be delivered when the network is back", "info");
    }
  } catch (e) {
    if (!(isCommandError(e) && e.type === "cancelled"))
      addToast(`Message not sent: ${errorMessage(e)}`, "error");
  }
}

export async function handleEditChannelMessage(
  channelId: string,
  messageId: string,
  newBody: string
): Promise<void> {
  try {
    await commands.editChannelMessage(channelId, messageId, newBody);
  } catch (e) {
    console.error("Failed to edit message:", e);
    addToast("Failed to edit message", "error");
  }
}

export async function handleDeleteChannelMessage(
  channelId: string,
  messageId: string
): Promise<void> {
  try {
    await commands.deleteChannelMessage(channelId, messageId);
  } catch (e) {
    console.error("Failed to delete message:", e);
    addToast("Failed to delete message", "error");
  }
}

/** A moderator removes someone else's message (plan E7.15): the Host's
 *  `ChannelMessageAdminDelete` checks `MANAGE_MESSAGES` and the intent gate
 *  reviews it. */
export async function handleAdminDeleteChannelMessage(
  communityId: string,
  channelId: string,
  messageId: string
): Promise<void> {
  try {
    await commands.adminDeleteChannelMessage(communityId, channelId, messageId);
  } catch (e) {
    console.error("Failed to remove message:", e);
    addToast(typeof e === "string" ? e : "Failed to remove message", "error");
  }
}

export async function handleRetryChannelMessage(
  channelId: string,
  messageId: number
): Promise<void> {
  const messages = communityState.channelMessages[channelId];
  if (!messages) return;
  const message = messages.find((m) => m.id === messageId);
  if (message?.status !== "failed") return;

  setCommunityState("channelMessages", channelId, (msgs) =>
    msgs.map((m) => (m.id === messageId ? { ...m, status: "sending" as const } : m))
  );

  try {
    const result = await commands.sendChannelMessage(channelId, message.body);
    setCommunityState("channelMessages", channelId, (msgs) =>
      msgs.map((m) =>
        m.id === messageId ? { ...m, status: result.status, serverMessageId: result.messageId } : m
      )
    );
  } catch {
    setCommunityState("channelMessages", channelId, (msgs) =>
      msgs.map((m) => (m.id === messageId ? { ...m, status: "failed" as const } : m))
    );
  }
}

// History reads share an order per channel, including pagination. A late
// reply must not restore history or a refusal superseded by a newer reply.
let historyRead = 0;
const appliedHistoryReads = new Map<string, number>();

function applyHistoryRead(channelId: string, read: number): boolean {
  if (read < (appliedHistoryReads.get(channelId) ?? 0)) return false;
  appliedHistoryReads.set(channelId, read);
  return true;
}

export async function handleLoadOlderMessages(
  communityId: string,
  channelId: string,
  beforeTimestamp: number,
  limit: number = 50
): Promise<boolean> {
  const read = ++historyRead;
  try {
    const messages = await commands.getOlderChannelMessages(
      communityId,
      channelId,
      beforeTimestamp,
      limit
    );
    if (!Array.isArray(messages)) {
      if (!applyHistoryRead(channelId, read)) return true;
      markMessagesWithdrawn(channelId, messages.withdrawn);
      return false;
    }
    if (communityState.withdrawnChannelMessages[channelId] || !applyHistoryRead(channelId, read)) {
      return true;
    }
    if (messages.length === 0) return false;
    const mapped = transformMessages(messages);
    setCommunityState("channelMessages", channelId, (prev) => [...mapped, ...(prev ?? [])]);
    return messages.length >= limit;
  } catch {
    console.error("Failed to load older messages");
    return false;
  }
}

function markMessagesWithdrawn(channelId: string, reason: string): void {
  batch(() => {
    setCommunityState("withdrawnChannelMessages", channelId, reason);
    setCommunityState("channelMessages", channelId, []);
  });
}

export async function handleLoadChannelMessages(channelId: string, limit: number): Promise<void> {
  const read = ++historyRead;
  try {
    const mark = readMark();
    setCommunityState("channelMessages", channelId, (rows) => rows ?? []);
    const messages = await commands.getChannelMessages(channelId, limit);
    if (!applyHistoryRead(channelId, read)) return;
    if (!Array.isArray(messages)) {
      markMessagesWithdrawn(channelId, messages.withdrawn);
      return;
    }
    setCommunityState("withdrawnChannelMessages", channelId, undefined);
    const mapped = transformMessages(messages);
    setCommunityState("channelMessages", channelId, (existing) =>
      mergeRead(existing ?? [], mapped, (m) => eventAfter(m.serverMessageId, mark))
    );
  } catch {
    if (read < (appliedHistoryReads.get(channelId) ?? 0)) return;
    console.error("Failed to load channel messages");
    addToast("Failed to load messages", "error");
  }
}

export async function handleSendVoiceMessage(
  communityId: string,
  channelId: string,
  pcmB64: string
): Promise<boolean> {
  try {
    await commands.sendVoiceMessage(communityId, channelId, pcmB64);
    return true;
  } catch (e) {
    const msg = typeof e === "string" ? e : "Voice message failed";
    console.error("Voice message failed:", e);
    addToast(msg, "error");
    return false;
  }
}

export async function handleForwardChannelMessage(
  sourceCommunityId: string,
  sourceChannelId: string,
  sourceMessageId: string,
  destCommunityId: string,
  destChannelId: string
): Promise<boolean> {
  try {
    await commands.forwardChannelMessage(
      sourceCommunityId,
      sourceChannelId,
      sourceMessageId,
      destCommunityId,
      destChannelId
    );
    addToast("Message forwarded", "success");
    return true;
  } catch (e) {
    const msg = typeof e === "string" ? e : "Forward failed";
    console.error("Forward failed:", e);
    addToast(msg, "error");
    return false;
  }
}

/**
 * Bulk-delete a set of channel messages as a moderator. The backend writes
 * one `GovernanceEntry::AdminDelete` per id (capped at 100) naming each
 * post's author (plan E3.3 M1), which every reader applies as a tombstone
 * "removed by" us (M4), and emits the `Deleted` event for our own row. Per
 * `feedback_no_fallback.md` we do NOT optimistically remove from the store —
 * the backend's local emit is the single source of truth.
 */
export async function handleBulkDeleteChannelMessages(
  communityId: string,
  channelId: string,
  messageIds: string[],
  reason?: string
): Promise<void> {
  if (messageIds.length === 0) {
    clearBulkSelection();
    return;
  }
  try {
    const deleted = await commands.bulkDeleteChannelMessages(
      communityId,
      channelId,
      messageIds,
      reason
    );
    clearBulkSelection();
    addToast(`Deleted ${deleted} message${deleted === 1 ? "" : "s"}`, "success");
  } catch (e) {
    const msg = typeof e === "string" ? e : "Bulk delete failed";
    console.error("Bulk delete failed:", e);
    addToast(msg, "error");
  }
}

export async function handleAddReaction(
  communityId: string,
  channelId: string,
  messageId: string,
  emoji: string
): Promise<void> {
  try {
    await commands.addReaction(communityId, channelId, messageId, emoji);
  } catch (e) {
    console.error("Failed to add reaction:", e);
    addToast("Failed to add reaction", "error");
  }
}

export async function handleRemoveReaction(
  communityId: string,
  channelId: string,
  messageId: string,
  emoji: string
): Promise<void> {
  try {
    await commands.removeReaction(communityId, channelId, messageId, emoji);
  } catch (e) {
    console.error("Failed to remove reaction:", e);
    addToast("Failed to remove reaction", "error");
  }
}

export async function handleVotePoll(
  communityId: string,
  channelId: string,
  pollId: string,
  selectedAnswers: number[]
): Promise<void> {
  try {
    await commands.votePoll(communityId, channelId, pollId, selectedAnswers);
    await handleLoadChannelMessages(channelId, 100);
  } catch (e) {
    console.error("Failed to vote in poll:", e);
    addToast("Failed to vote in poll", "error");
  }
}

export async function handleCreatePoll(
  communityId: string,
  channelId: string,
  messageId: string,
  question: string,
  answers: string[],
  multiSelect: boolean,
  durationSeconds?: number
): Promise<string | null> {
  try {
    const pollId = await commands.createPoll(
      communityId,
      channelId,
      messageId,
      question,
      answers,
      multiSelect,
      durationSeconds
    );
    await handleLoadChannelMessages(channelId, 100);
    return pollId;
  } catch (e) {
    console.error("Failed to create poll:", e);
    addToast("Failed to create poll", "error");
    return null;
  }
}

export async function handleClosePoll(
  communityId: string,
  channelId: string,
  pollId: string
): Promise<void> {
  try {
    await commands.closePoll(communityId, channelId, pollId);
    await handleLoadChannelMessages(channelId, 100);
  } catch (e) {
    console.error("Failed to close poll:", e);
    addToast("Failed to close poll", "error");
  }
}

export async function handlePinMessage(
  communityId: string,
  channelId: string,
  messageId: string
): Promise<void> {
  try {
    await commands.pinMessage(communityId, channelId, messageId);
  } catch (e) {
    console.error("Failed to pin message:", e);
    addToast("Failed to pin message", "error");
  }
}

export async function handleUnpinMessage(
  communityId: string,
  channelId: string,
  messageId: string
): Promise<void> {
  try {
    await commands.unpinMessage(communityId, channelId, messageId);
  } catch (e) {
    console.error("Failed to unpin message:", e);
    addToast("Failed to unpin message", "error");
  }
}

export async function handleGetChannelPins(
  communityId: string,
  channelId: string
): Promise<{ messageId: string; channelId: string; pinnedBy: string; pinnedAt: number }[]> {
  try {
    return await commands.getChannelPins(communityId, channelId);
  } catch (e) {
    console.error("Failed to get pins:", e);
    return [];
  }
}

/**
 * Our composer changed: whether it holds text, for the Host to decide what
 * typing to send (plan E3.4 S9), in edit order and never swallowed
 * (utils/draft_reports.ts).
 */
export function handleSendChannelTyping(
  communityId: string,
  channelId: string,
  typing: boolean
): Promise<void> {
  return sendDraftReport(`channel:${channelId}`, () =>
    commands.sendChannelTyping(communityId, channelId, typing)
  );
}
