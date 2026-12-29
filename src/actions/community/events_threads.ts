import type { CreateEventRequest } from "../../ipc/commands";
import { commands } from "../../ipc/commands";
import { isCommandError } from "../../ipc/commands/dto";
import { newestOf } from "../../ipc/commands/dto_history";
import type { MessageRef } from "../../ipc/commands/reading";
import { nodeNowMs } from "../../ipc/node_time";
import { eventAfter, readMark } from "../../stores/admission_events.store";
import { communityState, setCommunityState } from "../../stores/community.store";
import { addToast } from "../../stores/toast.store";
import { errorMessage } from "../../utils/error";
import { mergeRead } from "../../utils/message_merge";
import { transformMessages } from "../../utils/transformers";
import { transformEvent } from "./shared";

export async function handleLoadEvents(communityId: string): Promise<void> {
  try {
    const events = await commands.getEvents(communityId);
    setCommunityState("communities", communityId, "events", events.map(transformEvent));
  } catch (e) {
    console.error("Failed to load events:", e);
  }
}

export async function handleCreateEvent(
  communityId: string,
  request: CreateEventRequest
): Promise<string | null> {
  try {
    const eventId = await commands.createEvent(communityId, request);
    // Event will arrive via broadcast — but optimistically reload
    await handleLoadEvents(communityId);
    return eventId;
  } catch (e) {
    console.error("Failed to create event:", e);
    addToast("Failed to create event", "error");
    return null;
  }
}

export async function handleEditEvent(
  communityId: string,
  eventId: string,
  title?: string,
  description?: string,
  startTime?: number,
  endTime?: number,
  channelId?: string,
  maxAttendees?: number
): Promise<void> {
  try {
    await commands.editEvent(
      communityId,
      eventId,
      title,
      description,
      startTime,
      endTime,
      channelId,
      maxAttendees
    );
  } catch (e) {
    console.error("Failed to edit event:", e);
    addToast("Failed to edit event", "error");
  }
}

export async function handleDeleteEvent(communityId: string, eventId: string): Promise<void> {
  try {
    await commands.deleteEvent(communityId, eventId);
  } catch (e) {
    console.error("Failed to delete event:", e);
    addToast("Failed to delete event", "error");
  }
}

export async function handleCancelEvent(communityId: string, eventId: string): Promise<void> {
  try {
    await commands.cancelEvent(communityId, eventId);
  } catch (e) {
    console.error("Failed to cancel event:", e);
    addToast("Failed to cancel event", "error");
  }
}

export async function handleRsvpEvent(
  communityId: string,
  eventId: string,
  status: string
): Promise<void> {
  try {
    await commands.rsvpEvent(communityId, eventId, status);
  } catch (e) {
    console.error("Failed to RSVP:", e);
    addToast("Failed to update RSVP", "error");
  }
}

export async function handleCreateThread(
  communityId: string,
  channelId: string,
  name: string | null,
  starter: MessageRef,
  forumTag?: string | null,
  autoArchiveSeconds?: number
): Promise<string | null> {
  try {
    const threadId = await commands.createThread(
      communityId,
      channelId,
      name,
      starter,
      forumTag,
      autoArchiveSeconds
    );
    // Thread will arrive via broadcast — but optimistically reload
    await handleLoadChannelThreads(communityId, channelId);
    return threadId;
  } catch (e) {
    console.error("Failed to create thread:", e);
    addToast("Failed to create thread", "error");
    return null;
  }
}

export async function handleLoadChannelThreads(
  communityId: string,
  channelId: string
): Promise<void> {
  try {
    // Every thread, archived ones flagged: the list shows them apart and
    // an archived one can be opened and reopened (walk 18 (b)).
    const threads = await commands.getChannelThreads(communityId, channelId);
    setCommunityState("channelThreads", channelId, threads);
  } catch (e) {
    // The Host refuses the list when we may no longer view the channel (a
    // view overwrite): it lists no threads to us, so none are shown, never
    // the list from before, and its reason is said.
    if (isCommandError(e) && e.type === "failed" && e.data.code === 403) {
      // Said once, as the threads we showed go: a later re-read of a list
      // already empty (another permission event) stays quiet.
      const shown = (communityState.channelThreads[channelId]?.length ?? 0) > 0;
      setCommunityState("channelThreads", channelId, []);
      if (shown) addToast(e.data.message, "info");
      return;
    }
    console.error("Failed to load channel threads:", e);
    addToast("Failed to load threads", "error");
  }
}

export async function handleCreateForumPost(
  communityId: string,
  channelId: string,
  name: string,
  body: string,
  forumTag?: string | null
): Promise<string | null> {
  // One Host request creates the thread and queues its starter (plan FT1):
  // created, or refused with nothing created and the Host's reason shown.
  try {
    const created = await commands.createForumPost(
      communityId,
      channelId,
      name,
      body.trim(),
      forumTag
    );
    // Its starter is shown from the Host's event, as every reply is.
    await handleLoadChannelThreads(communityId, channelId);
    return created.threadId;
  } catch (e) {
    addToast(errorMessage(e), "error");
    return null;
  }
}

/** Whether the Host took the reply: on a refusal the composer keeps its text. */
export async function handleSendThreadMessage(
  communityId: string,
  threadId: string,
  body: string,
  alsoToChannel: boolean
): Promise<boolean> {
  if (!body.trim()) return false;
  const archivedIn = Object.values(communityState.channelThreads)
    .flat()
    .find((t) => t.id === threadId && t.archived)?.channelId;
  try {
    // Shown from the Host's event once it is queued, and its state follows as
    // `channelSendStatus`, as for a channel post. A refusal is the only error.
    await commands.sendThreadMessage(communityId, threadId, body.trim(), alsoToChannel);
    // A reply after the archive revives the thread (the Host's listing,
    // `is_thread_archived`): re-read it rather than decide it here.
    if (archivedIn) await handleLoadChannelThreads(communityId, archivedIn);
    return true;
  } catch (e) {
    addToast(`Reply not sent: ${errorMessage(e)}`, "error");
    return false;
  }
}

export async function handleLoadThreadMessages(
  communityId: string,
  threadId: string,
  limit: number
): Promise<void> {
  try {
    const mark = readMark();
    setCommunityState("threadMessages", threadId, (rows) => rows ?? []);
    const page = newestOf(await commands.getThreadMessages(communityId, threadId, limit));
    const mapped = transformMessages(page.messages);
    // The page may answer after a reply was sent or received (walk 14,
    // M76: the late page replaced our own reply's bubble), and earlier
    // replies may be loaded beyond it: the channel's read merge keeps both,
    // and refreshes every row the page holds (CP1: a held reply judged).
    setCommunityState("threadMessages", threadId, (prev) =>
      mergeRead(prev ?? [], mapped, (m) => eventAfter(m.serverMessageId, mark))
    );
  } catch (e) {
    console.error("Failed to load thread messages:", e);
    addToast("Failed to load thread messages", "error");
  }
}

export async function handleArchiveThread(communityId: string, threadId: string): Promise<void> {
  try {
    await commands.archiveThread(communityId, threadId);
  } catch (e) {
    console.error("Failed to archive thread:", e);
    addToast("Failed to archive thread", "error");
  }
}

export async function handleUnarchiveThread(communityId: string, threadId: string): Promise<void> {
  try {
    await commands.unarchiveThread(communityId, threadId);
  } catch (e) {
    console.error("Failed to unarchive thread:", e);
    addToast("Failed to unarchive thread", "error");
  }
}

export async function handleAddGameServer(
  communityId: string,
  gameId: string,
  label: string,
  address: string
): Promise<string | null> {
  try {
    const serverId = await commands.addGameServer(communityId, gameId, label, address);
    // Optimistically add to store
    setCommunityState("gameServers", communityId, (prev) => [
      ...(prev ?? []),
      { id: serverId, gameId, label, address, addedBy: "", createdAt: nodeNowMs() },
    ]);
    return serverId;
  } catch (e) {
    console.error("Failed to add game server:", e);
    addToast("Failed to add game server", "error");
    return null;
  }
}

export async function handleRemoveGameServer(communityId: string, serverId: string): Promise<void> {
  try {
    await commands.removeGameServer(communityId, serverId);
    setCommunityState("gameServers", communityId, (prev) =>
      (prev ?? []).filter((s) => s.id !== serverId)
    );
  } catch (e) {
    console.error("Failed to remove game server:", e);
    addToast("Failed to remove game server", "error");
  }
}

export async function handleLoadGameServers(communityId: string): Promise<void> {
  try {
    const servers = await commands.getGameServers(communityId);
    setCommunityState("gameServers", communityId, servers);
  } catch (e) {
    console.error("Failed to load game servers:", e);
  }
}
