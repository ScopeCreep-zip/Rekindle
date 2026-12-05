import { type Component, createMemo, For, Show } from "solid-js";
import MessageInput from "../components/chat/MessageInput";
import SkinTreeWindow from "../components/skin-tree/SkinTreeWindow";
import { SlotMount, SlotProvider } from "../components/skin-tree/slots";
import Titlebar from "../components/titlebar/Titlebar";
import CallPipelineHost from "../components/voice/call_stage/CallPipelineHost";
import { skinLayoutMode } from "../hooks/skin_layout";
import { skinShell } from "../hooks/useSkin";
import { formatTimestamp } from "../utils/formatting";
import { removalText } from "../utils/removal_text";
import { setWindowKind } from "../utils/window_kind";
import CommunityMainPane from "./community_window/CommunityMainPane";
import CommunityModals from "./community_window/CommunityModals";
import CommunityRightPanel from "./community_window/CommunityRightPanel";
import CommunitySidebar from "./community_window/CommunitySidebar";
import { postingDisabledReason } from "./community_window/postingDisabledReason";
import { useCommunityWindow } from "./community_window/useCommunityWindow";

const CommunityWindow: Component = () => {
  const vm = useCommunityWindow();
  // The window's kind (plan SB1), as its label names it: the browser is the
  // community window opened with no community (`/community`, no `id`).
  const kind = new URLSearchParams(window.location.search).get("id")
    ? "community"
    : "community-browser";

  setWindowKind(kind);
  // The Host drops the community row on leave. Keep its last title in this window.
  const title = createMemo<string>(
    (previous) =>
      vm.activeCommunity()?.name ?? (vm.leftReason() ? previous : undefined) ?? "Community"
  );
  // The device control owns the explanation for its held operation.
  const catchUpNotices = createMemo(() =>
    vm.catchUpPending().filter((op) => op.kind !== "deviceReEnrol")
  );

  return (
    <SlotProvider>
      {/* `data-skin-window` names the pack frame the Host composes for a
      community window (plan SKW1: the pack's chat window). */}
      <div
        class="app-frame community-window"
        data-skin-frame={kind === "community" ? "community" : undefined}
        data-skin-window={
          kind === "community" && skinLayoutMode() === "authored" ? "community" : undefined
        }
        data-skin-layout={kind === "community" ? skinLayoutMode() : undefined}
      >
        {/* Headless: keeps the community voice/video WebCodecs pipeline alive
        across channel navigation, publishing it to the main-pane CallStage. */}
        <Show when={!vm.leftReason()}>
          <CallPipelineHost communityId={vm.selectedCommunityId()} />
        </Show>
        {/* Architecture §32 a11y — keyboard skip link past the navigation
        rails; MessageList's container carries id="main-content". */}
        <a href="#main-content" class="skip-link">
          Skip to messages
        </a>
        {/* A community window wears the pack's frame (plan SKW1): its title
        bar, window buttons, menus and borders, the community's name in its
        chatTitle node; the rails and messages mount into its chat area and
        the composer into its edit slot. The browser, and a pack serving
        none, keep the app's own titlebar. */}
        <Show
          when={kind === "community" ? skinShell("community") : undefined}
          keyed
          fallback={<Titlebar title={title()} showMaximize />}
        >
          {(shell) => (
            <SkinTreeWindow
              shell={shell}
              views={() => null}
              communities={() => null}
              chatTitle={title}
              leftReason={vm.leftReason}
            />
          )}
        </Show>
        <SlotMount slot="chatArea">
          <Show
            when={!vm.leftReason()}
            fallback={
              <main class="community-main community-left" id="main-content" tabindex="-1">
                <div class="removal-banner" id="community-left-notice" role="status">
                  {vm.leftReason()}
                </div>
                <SlotMount slot="chatEdit">
                  <MessageInput
                    label="Message"
                    communityId={vm.selectedCommunityId()}
                    peerId=""
                    onSend={vm.handleChannelSend}
                    sendButton
                    disabled
                    disabledMessage={postingDisabledReason(undefined, undefined, vm.leftReason())}
                    disabledNoticeId="community-left-notice"
                  />
                </SlotMount>
              </main>
            }
          >
            {/* Plan E3.2 S9 (A/B R5-2): our own removal, from the live event or
          the community's stored `removed` state, so it survives a restart. */}
            <Show when={vm.ownRemoval()}>
              {(removed) => (
                <div class="removal-banner" role="alert">
                  <span class="removal-banner-text">
                    {removalText(vm.activeCommunity()?.name ?? "", removed())}
                  </span>
                </div>
              )}
            </Show>
            {/* Plan JW: a join the inviter refused after it returned, in the
          Host's words; the window stays, with its normal close control. */}
            <Show when={vm.joinWithdrawn()}>
              {(text) => (
                <div class="removal-banner" role="alert">
                  <span class="removal-banner-text" id="join-withdrawn">
                    {text()}
                  </span>
                </div>
              )}
            </Show>
            {/* FX3: no local key mint; while a rotated key is missing we wait for a
          member who holds it, and say so. The Host supplies the posting gate. */}
            <Show when={vm.keyPending()}>
              {(k) => (
                <div class="key-pending-notice" role="status">
                  Waiting for the community key from a member…
                  <Show when={k().sinceMs}>
                    {(since) => (
                      <span class="key-pending-since"> since {formatTimestamp(since())}</span>
                    )}
                  </Show>
                </div>
              )}
            </Show>
            {/* S7d-keys.10: other governance writes the Host holds until signed. */}
            <Show when={catchUpNotices().length > 0}>
              <div class="key-pending-notice catch-up-notice" role="status">
                <For each={catchUpNotices()}>
                  {(op, i) => (
                    <>
                      {i() > 0 ? " · " : ""}
                      <span class="catch-up-op">{op.label}</span>
                    </>
                  )}
                </For>
              </div>
            </Show>
            <div class="community-layout">
              <CommunitySidebar vm={vm} />
              <CommunityMainPane vm={vm} />
              <CommunityRightPanel vm={vm} />
            </div>
          </Show>
        </SlotMount>

        <Show when={!vm.leftReason()}>
          <CommunityModals vm={vm} />
        </Show>
      </div>
    </SlotProvider>
  );
};

export default CommunityWindow;
