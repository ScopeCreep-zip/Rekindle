import { type Component, createMemo, createSignal, For, onCleanup, onMount, Show } from "solid-js";
import { handleAcceptGroupCall, handleEndGroupCall } from "../../actions/calls.actions";
import { handleLoadDisappearingTimer } from "../../actions/disappearing.actions";
import {
  handleDiscardGroupSend,
  handleGroupDisplayed,
  handleGroupDraftChanged,
  handleLeaveGroupDm,
  handleLoadGroupDms,
  handleLoadGroupMessages,
  handleRenameGroupDm,
  handleRetryGroupSend,
  handleSendGroupDm,
} from "../../actions/group-dm.actions";
import { registerShellRunner } from "../../actions/skin.actions";
import { handleClose } from "../../actions/titlebar.actions";
import StartGroupCallModal, {
  type GroupCallTarget,
} from "../../components/buddy-list/StartGroupCallModal";
import DisappearingTimerControl from "../../components/chat/DisappearingTimerControl";
import GameLobbyCard from "../../components/chat/GameLobbyCard";
import InviteToRoomModal from "../../components/chat/InviteToRoomModal";
import MessageInput from "../../components/chat/MessageInput";
import MessageList from "../../components/chat/MessageList";
import TypingIndicator from "../../components/chat/TypingIndicator";
import OwnRecordsWait from "../../components/common/OwnRecordsWait";
import SkinTreeWindow from "../../components/skin-tree/SkinTreeWindow";
import { SlotMount } from "../../components/skin-tree/slots";
import Titlebar from "../../components/titlebar/Titlebar";
import GroupRingLegs from "../../components/voice/GroupRingLegs";
import { loadGroupRingStatus, subscribeCallEvents } from "../../handlers/calls/events";
import { subscribeGroupChatEvents } from "../../handlers/group-dm.handlers";
import { skinLayoutMode } from "../../hooks/skin_layout";
import { skinAuthorsGroupCall, skinShell } from "../../hooks/useSkin";
import { startEventStream, type UnlistenFn } from "../../ipc/channels";
import { authState } from "../../stores/auth.store";
import { callsState, setCallsState } from "../../stores/calls.store";
import type { Message } from "../../stores/chat.store";
import { groupDmState } from "../../stores/group-dm.store";
import { hydrateState } from "../../stores/hydrate";

/// The chat window's group mode (plan E2.6): the group's stored history
/// (`group_dm_messages`) with members' messages as they arrive, its members
/// as the Host labels them, who is typing, our send (its echo following
/// `sendStatus`: queued, sent or failed, with Retry and Discard), our
/// typing reported per edit, and Leave (reviewed by the Host). `groupId` is 32 hex; the
/// backend builds the URL (`windows::open_chat_window`).
const GroupChat: Component<{ groupId: string }> = (props) => {
  const groupId = props.groupId;
  const group = createMemo(() => groupDmState.groups[groupId]);
  const name = createMemo(() => group()?.name ?? "Group DM");
  const members = createMemo(() => group()?.members ?? []);
  const memberList = createMemo(() =>
    members()
      .map((m) => m.label)
      .join(", ")
  );
  const memberNames = createMemo(() => {
    const names: Record<string, string> = {};
    for (const m of members()) names[m.key] = m.label;
    return names;
  });
  const messages = createMemo(() => groupDmState.conversations[groupId]?.messages ?? []);
  const typingNames = createMemo(() => {
    const typing = groupDmState.conversations[groupId]?.typing ?? {};
    return Object.values(typing).filter((name): name is string => !!name);
  });

  // Stored history is in: from here on, new messages are announced (§13b).
  const [historyReady, setHistoryReady] = createSignal(false);
  const unlisteners: Promise<UnlistenFn>[] = [];
  // Focusing the window displays what it shows: received disappearing
  // timers start (plan E7.1).
  const onFocus = (): void => handleGroupDisplayed(groupId);
  onMount(async () => {
    unlisteners.push(
      ...subscribeGroupChatEvents(groupId, () => authState.publicKey ?? "", onFocus),
      subscribeCallEvents({ owner: false, groupScope: groupId })
    );
    await startEventStream(() => {
      setCallsState("groupCall", null);
      setCallsState("groupRings", {});
      void hydrateState();
      void loadGroupRingStatus();
    });
    await hydrateState();
    await handleLoadGroupDms();
    await loadGroupRingStatus();
    await Promise.all([handleLoadGroupMessages(groupId, 50), handleLoadDisappearingTimer(groupId)]);
    setHistoryReady(true);
    window.addEventListener("focus", onFocus);
  });
  // GV2: this group's Call (HostGroupVoiceChat) answers with Start Group
  // Call for this group, shown here, where it was pressed.
  const [callTarget, setCallTarget] = createSignal<GroupCallTarget | null>(null);
  onCleanup(
    registerShellRunner((op) => {
      if (op.kind !== "startGroupCall") return false;
      setCallTarget(op.arg);
      return true;
    })
  );
  onCleanup(() => {
    window.removeEventListener("focus", onFocus);
    for (const p of unlisteners) p.then((unlisten) => unlisten());
  });

  const held = createMemo(() => !!group() && !group().pending);
  const [lobbyRow, setLobbyRow] = createSignal<HTMLDivElement>();
  const compactLobbyRow = () => (skinLayoutMode() === "reflowed" ? lobbyRow() : undefined);

  // The message our next send replies to (plan G-replies), from a bubble's
  // Reply; cleared once sent or dismissed.
  const [replying, setReplying] = createSignal<Message | null>(null);

  async function send(body: string, replyTo: string | null): Promise<void> {
    setReplying(null);
    const err = await handleSendGroupDm(groupId, body, replyTo);
    if (err) console.error("group_dm_send failed:", err);
  }

  async function leave(): Promise<void> {
    const err = await handleLeaveGroupDm(groupId);
    if (!err) handleClose();
  }

  // Rename and Invite (plan E7.2 G7/G8) are always listed; the Host's
  // verdict (`renameRefused`, `inviteRefused`) disables each with its reason.
  const refused = (action: "renameRefused" | "inviteRefused" | "callRefused"): string | null => {
    const g = group();
    return g ? g[action] : "This group is not in your list.";
  };
  const renameRefused = () => refused("renameRefused");
  const inviteRefused = () => refused("inviteRefused");
  const callRefused = () => refused("callRefused");
  // The group's call in every layout (never hidden): this group's call when
  // active (Leave), ringing (Join), else Call, which opens Start Group Call
  // for the group, its other members ticked (GV2).
  const activeCall = (): string | null =>
    callsState.groupCall?.control === "leave" ? callsState.groupCall.callId : null;
  const ringingCall = (): string | null =>
    callsState.groupCall?.control === "join" ? callsState.groupCall.callId : null;
  // Our own ring for this group (GV3): Cancel ends it.
  const ourRing = (): string | null =>
    callsState.groupCall?.control === "cancel" ? callsState.groupCall.callId : null;
  const ringStatus = () =>
    Object.values(callsState.groupRings)
      .filter((ring) => ring?.groupId === groupId)
      .sort((left, right) => (right?.expiresAtMs ?? 0) - (left?.expiresAtMs ?? 0))[0];
  const groupCallControl = (): "start" | "join" | "cancel" | "end" => {
    if (activeCall()) return "end";
    if (ourRing()) return "cancel";
    if (ringingCall()) return "join";
    return "start";
  };
  function pressCall(): void {
    const active = activeCall();
    if (active) return void handleEndGroupCall(active);
    const ours = ourRing();
    if (ours) return void handleEndGroupCall(ours);
    const ringing = ringingCall();
    if (ringing) return void handleAcceptGroupCall(ringing);
    if (callRefused() !== null) return;
    setCallTarget({
      groupId,
      groupName: name(),
      members: members()
        .filter((m) => m.key !== authState.publicKey)
        .map((m) => ({ pubkey: m.key, displayName: m.label })),
    });
  }
  const [renaming, setRenaming] = createSignal<string | null>(null);
  const [inviting, setInviting] = createSignal(false);
  const [roomError, setRoomError] = createSignal<string | null>(null);

  async function rename(e: Event): Promise<void> {
    e.preventDefault();
    const next = renaming()?.trim() ?? "";
    if (!next) return;
    const err = await handleRenameGroupDm(groupId, next);
    setRoomError(err);
    if (!err) setRenaming(null);
  }

  return (
    <>
      {/* A pack's chat tree (plan SK17-2) draws the window; the group's name
       *  is its chatTitle; without one, the app's titlebar. */}
      <Show
        when={skinShell("chat")}
        keyed
        fallback={<Titlebar title={`Chat — ${name()}`} showMaximize />}
      >
        {(shell) => (
          <SkinTreeWindow
            shell={shell}
            views={() => null}
            communities={() => null}
            chatTitle={name}
          />
        )}
      </Show>
      <div id="main-content" tabindex="-1" class="window-main">
        {/* One chat-area mount keeps the header, compact lobby row and
         * transcript in order when the skin changes. */}
        <SlotMount slot="chatArea">
          <div class="group-chat-header">
            <ul class="group-chat-members" aria-label={`Members of ${name()}`} title={memberList()}>
              <For each={members()}>{(m) => <li class="group-chat-member">{m.label}</li>}</For>
            </ul>
            <div class="group-chat-actions">
              <Show when={held()}>
                <DisappearingTimerControl conversation={groupId} label={name()} compact />
              </Show>
              <Show
                when={renaming() !== null}
                fallback={
                  <button
                    type="button"
                    class="form-btn-secondary group-chat-action group-chat-rename-control"
                    aria-disabled={renameRefused() !== null ? "true" : undefined}
                    aria-describedby={renameRefused() !== null ? "group-rename-reason" : undefined}
                    title={renameRefused() ?? `Rename ${name()}`}
                    onClick={() => renameRefused() === null && setRenaming(name())}
                  >
                    Rename
                  </button>
                }
              >
                <form
                  class="group-chat-rename group-chat-rename-control"
                  onSubmit={(e) => void rename(e)}
                >
                  <input
                    class="form-input group-chat-rename-input"
                    aria-label={`New name for ${name()}`}
                    value={renaming() ?? ""}
                    onInput={(e) => setRenaming(e.currentTarget.value)}
                    onKeyDown={(e) => e.key === "Escape" && setRenaming(null)}
                    ref={(el) => queueMicrotask(() => el.select())}
                  />
                </form>
              </Show>
              <Show when={!skinAuthorsGroupCall(groupCallControl())}>
                <button
                  type="button"
                  class="form-btn-secondary group-chat-action group-chat-call"
                  aria-disabled={
                    activeCall() === null &&
                    ourRing() === null &&
                    ringingCall() === null &&
                    callRefused() !== null
                      ? "true"
                      : undefined
                  }
                  title={
                    activeCall()
                      ? "Leave the call"
                      : ourRing()
                        ? "Cancel the call"
                        : ringingCall()
                          ? "Join the call"
                          : (callRefused() ?? `Call ${name()}`)
                  }
                  aria-description={
                    activeCall() === null && ourRing() === null && ringingCall() === null
                      ? (callRefused() ?? undefined)
                      : undefined
                  }
                  onClick={pressCall}
                  data-chat-call={groupCallControl()}
                >
                  {activeCall()
                    ? "Leave call"
                    : ourRing()
                      ? "Cancel call"
                      : ringingCall()
                        ? "Join call"
                        : "Call"}
                </button>
              </Show>
              <GroupRingLegs status={ringStatus()} />
              <button
                type="button"
                class="form-btn-secondary group-chat-action group-chat-invite"
                aria-disabled={inviteRefused() !== null ? "true" : undefined}
                aria-describedby={inviteRefused() !== null ? "group-invite-reason" : undefined}
                title={inviteRefused() ?? `Invite friends to ${name()}`}
                onClick={() => inviteRefused() === null && setInviting(true)}
              >
                Invite…
              </button>
              <span class="sr-only" id="group-rename-reason">
                {renameRefused()}
              </span>
              <span class="sr-only" id="group-invite-reason">
                {inviteRefused()}
              </span>
              <button
                type="button"
                class="form-btn-secondary group-chat-leave"
                aria-label={`Leave ${name()}`}
                onClick={() => void leave()}
              >
                Leave
              </button>
              <Show when={held()}>
                <GameLobbyCard
                  groupId={groupId}
                  memberNames={memberNames()}
                  compactRow={compactLobbyRow}
                />
              </Show>
            </div>
          </div>
          <div data-chat-row="game-lobby" ref={setLobbyRow} />
          <Show when={roomError()}>
            {(message) => (
              <div class="form-error group-chat-error" role="alert">
                {message()}
              </div>
            )}
          </Show>
          <InviteToRoomModal
            groupId={inviting() ? groupId : null}
            onClose={() => setInviting(false)}
          />
          <MessageList
            messages={messages()}
            ownName={authState.displayName ?? "You"}
            peerName={name()}
            memberNames={memberNames()}
            onRetry={(id) => void handleRetryGroupSend(groupId, id)}
            onDiscard={(id) => void handleDiscardGroupSend(groupId, id)}
            onReply={(m) => setReplying(m)}
            historyReady={historyReady()}
          />
        </SlotMount>
        <SlotMount slot="typingNotice">
          <TypingIndicator
            isTyping={typingNames().length > 0}
            peerName={typingNames().join(", ")}
          />
        </SlotMount>
        {/* A group send waits until our identity is published (plan E2.5
         *  FC3); the composer says so while it is not. */}
        <SlotMount slot="chatEdit">
          <OwnRecordsWait active={true} />
          <MessageInput
            label={`Message ${name()}`}
            peerId={groupId}
            onSend={(_, body, replyToId) => void send(body, replyToId ?? null)}
            replyTo={(() => {
              const m = replying();
              if (!m?.serverMessageId) return null;
              const senderName = m.isOwn
                ? (authState.displayName ?? "You")
                : (memberNames()[m.senderId] ?? name());
              return { senderName, body: m.body, messageId: m.serverMessageId };
            })()}
            onDismissReply={() => setReplying(null)}
            sendButton
            onDraftChanged={(body) => handleGroupDraftChanged(groupId, body)}
            disabled={!held()}
            disabledMessage="You can send once you are in this group."
          />
        </SlotMount>
        <Show when={!group()}>
          <div class="empty-placeholder-subtitle" role="status">
            This group is not in your list.
          </div>
        </Show>
      </div>
      <StartGroupCallModal
        isOpen={callTarget() !== null}
        group={callTarget()}
        onClose={() => setCallTarget(null)}
      />
    </>
  );
};

export default GroupChat;
