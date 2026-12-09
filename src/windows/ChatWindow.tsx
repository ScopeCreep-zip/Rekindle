import { type Component, Match, onCleanup, onMount, Show, Switch } from "solid-js";
import { callOps, friendOps, menuOps, muteOps, popupOps } from "../actions/shell_runners";
import {
  registerShellRunner,
  runAddressedShellOp,
  sendSkinSelection,
} from "../actions/skin.actions";
import SkinFrame from "../components/common/SkinFrame";
import { SlotProvider } from "../components/skin-tree/slots";
import Titlebar from "../components/titlebar/Titlebar";
import { skinLayoutMode } from "../hooks/skin_layout";
import { useChatSearchChord } from "../hooks/useChatSearchChord";
import { subscribeSkinShell, subscribeSkinSignals } from "../ipc/channels";
import { setSkinSignals } from "../stores/skin-signals.store";
import { setWindowKind } from "../utils/window_kind";
import DirectChat from "./chat_window/DirectChat";
import GroupChat from "./chat_window/GroupChat";

/// The one chat window (plan E2.3): `?peer=<identity key>` is a 1:1
/// conversation, `?group=<group id>` a group DM (32 hex, plan E2.6
/// ). The backend builds both URLs (`windows::open_chat_window`).
const ChatWindow: Component = () => {
  const params = new URLSearchParams(window.location.search);
  const peer = params.get("peer") ?? "";
  const group = params.get("group") ?? "";
  useChatSearchChord(group ? null : peer || null);
  // The Host's signals for this window (skin-signals:<label>): a chat
  // tree's state triggers read them, its talkingState among them.
  const unlisteners = [
    subscribeSkinSignals(setSkinSignals),
    subscribeSkinShell(runAddressedShellOp),
  ];
  // The groups the chat trees serve (shell_runners): the File, Tool and
  // Help menus, a pack popup, the friend's profile, a call and mute. No
  // friend chat, room or download: no chat tree lays one.
  const unregister = [menuOps, popupOps, friendOps, callOps, muteOps].map((run) =>
    registerShellRunner(run)
  );
  onMount(() => {
    // A group window's selection is its group (as a 1:1 window's is its
    // friend, useChatSearchChord): the Host builds the group's call, and
    // its capabilities, from it (reads.rs group_call); without it a pack's
    // Call fell to the 1:1 path, drawn disabled with no friend selected.
    if (group) void sendSkinSelection({ kind: "group", arg: { groupId: group } });
  });
  onCleanup(() => {
    for (const subscription of unlisteners) void subscription.then((off) => off());
    for (const off of unregister) off();
  });

  // The window's kind (plan SB1), as its label names it: a group's or a 1:1's.
  setWindowKind(group ? "group-chat" : "chat");
  return (
    // `chat-window` scopes the chat window's skin surfaces (plan E7.7.7).
    // `data-skin-window` names the skin's chat frame layout (plan SK0 S2).
    <SlotProvider>
      <div
        class="app-frame chat-window"
        data-skin-frame="chat"
        data-skin-window={skinLayoutMode() === "authored" ? "chat" : undefined}
        data-skin-layout={skinLayoutMode()}
      >
        <Show when={skinLayoutMode() === "authored"}>
          <SkinFrame />
        </Show>
        {/* Architecture §32 a11y — keyboard skip link past the header. */}
        <a href="#main-content" class="skip-link">
          Skip to messages
        </a>
        <Switch
          fallback={
            <>
              <Titlebar title="Chat" showMaximize />
              <div class="empty-placeholder">
                <div class="empty-placeholder-title">No conversation selected</div>
                <div class="empty-placeholder-subtitle">Open a chat from the buddy list.</div>
              </div>
            </>
          }
        >
          <Match when={group}>
            <GroupChat groupId={group} />
          </Match>
          <Match when={peer}>
            <DirectChat peerId={peer} />
          </Match>
        </Switch>
      </div>
    </SlotProvider>
  );
};

export default ChatWindow;
