import { reconcile } from "solid-js/store";
import { commands, type GroupDmView } from "../ipc/commands";
import { newestOf } from "../ipc/commands/dto_history";
import { disappearingState } from "../stores/disappearing.store";
import { groupDmState, setGroupDmState } from "../stores/group-dm.store";
import { afterDraftReports, sendDraftReport } from "../utils/draft_reports";
import { errorMessage } from "../utils/error";
import { mergeRead } from "../utils/message_merge";
import { transformDmMessage } from "../utils/transformers";
import { awaitsExpiry } from "./disappearing.actions";

// Group DMs (plan E2.6). Each action calls the Host and renders what it
// answers; validation, the member caps and the review are the Host's.

/** Reload the groups and pending invites from the Host. */
export async function handleLoadGroupDms(): Promise<void> {
  try {
    const list = await commands.groupDmList();
    const byId: Record<string, GroupDmView> = {};
    for (const g of list) byId[g.groupId] = g;
    setGroupDmState("groups", reconcile(byId));
  } catch (e) {
    console.error("group_dm_list failed", e);
  }
}

/** Create a group; `null` on success, else the Host's error. */
export async function handleCreateGroupDm(name: string, members: string[]): Promise<string | null> {
  try {
    await commands.groupDmCreate(name, members);
    await handleLoadGroupDms();
    return null;
  } catch (e) {
    return errorMessage(e);
  }
}

async function answer(run: () => Promise<unknown>): Promise<string | null> {
  try {
    await run();
    await handleLoadGroupDms();
    return null;
  } catch (e) {
    return errorMessage(e);
  }
}

export const handleAcceptGroupDm = (groupId: string) =>
  answer(() => commands.groupDmAccept(groupId));
export const handleDeclineGroupDm = (groupId: string) =>
  answer(() => commands.groupDmDecline(groupId));
export const handleLeaveGroupDm = (groupId: string) => answer(() => commands.groupDmLeave(groupId));
/** Rename a group we created (plan E7.2 G7); the Host reviews it. */
export const handleRenameGroupDm = (groupId: string, name: string) =>
  answer(() => commands.groupDmRename(groupId, name));
/** Invite friends into a group we created (plan E7.2 G8); the Host reviews it. */
export const handleInviteToGroupDm = (groupId: string, members: string[]) =>
  answer(() => commands.groupDmInvite(groupId, members));

export function handleOpenGroupChat(groupId: string): void {
  void commands.openGroupChatWindow(groupId);
}

/** Load the group's newest `limit` stored messages (timer notices are stored
 *  rows too, plan E7.1). */
export async function handleLoadGroupMessages(groupId: string, limit: number): Promise<void> {
  try {
    const page = newestOf(await commands.groupDmMessages(groupId, limit));
    const held = groupDmState.conversations[groupId];
    setGroupDmState("conversations", groupId, {
      messages: mergeRead(held?.messages ?? [], page.messages.map(transformDmMessage)),
      typing: held?.typing ?? {},
    });
  } catch (e) {
    console.error("group_dm_messages failed", e);
  }
}

/** The Host has recorded what this window showed, and started the
 *  disappearing timers of it (plan E7.1): their expiry is read from the
 *  stored rows. */
export function handleGroupMessagesRead(groupId: string): void {
  const messages = groupDmState.conversations[groupId]?.messages ?? [];
  if (awaitsExpiry(messages, disappearingState.timers[groupId]))
    void handleLoadGroupMessages(groupId, Math.max(50, messages.length));
}

/** Send `body` to the group; once the Host commits its row, the stored
 *  history (with our queued echo) is read again, and its state then
 *  follows `sendStatus`. `null` on success, else the Host's error. */
export async function handleSendGroupDm(
  groupId: string,
  body: string,
  replyTo: string | null = null
): Promise<string | null> {
  try {
    // Nothing is drawn here: once the send commits, the Host publishes our
    // own row (`messageSent`, plan E6.11) to this window, upserted by its
    // stored id (handlers/group-dm.handlers.ts).
    await afterDraftReports(`group:${groupId}`, () => commands.groupDmSend(groupId, body, replyTo));
    return null;
  } catch (e) {
    return errorMessage(e);
  }
}

/** Report the draft to the group after each edit: whether it holds text.
 *  The Host decides what the members see, as for a peer; typing is best
 *  effort, so a failed report is dropped. */
/** Our group composer changed: whether it holds text, in edit order and
 *  never swallowed (utils/draft_reports.ts). */
export function handleGroupDraftChanged(groupId: string, body: string): void {
  void sendDraftReport(`group:${groupId}`, () =>
    commands.groupDmTyping(groupId, body.trim().length > 0)
  );
}
