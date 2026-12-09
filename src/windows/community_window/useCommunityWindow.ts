import { createEffect, createSignal, on, onCleanup, onMount } from "solid-js";
import {
  handleArchiveThread,
  handleGetChannelPins,
  handleLoadChannelMessages,
  handleLoadChannelThreads,
  handleLoadEvents,
  handleLoadGameServers,
  handleLoadOlderMessages,
  handleLoadOnboardingConfig,
  handleLoadThreadMessages,
  handleLoadWelcomeScreen,
  handleSendChannelMessage,
  handleSendChannelTyping,
  handleSelectChannel as storeSyncSelectChannel,
  handleSelectCommunity as storeSyncSelectCommunity,
} from "../../actions/community.actions";
import { muteOps, popupOps } from "../../actions/shell_runners";
import { registerShellRunner, sendSkinSelection } from "../../actions/skin.actions";
import { handleJoinVoice, initVoiceEventListener } from "../../actions/voice.actions";
import type { GlyphName } from "../../components/common/glyph_art";
import {
  subscribeCommunityEventDispatcher,
  subscribeCommunityVoiceEvents,
} from "../../handlers/community.handlers";
import { subscribeCommunityPresenceEvents } from "../../handlers/presence-events.handlers";
import {
  startEventStream,
  subscribeCommunityFocusChannel,
  subscribeSkinSignals,
  type UnlistenFn,
} from "../../ipc/channels";
import { commands } from "../../ipc/commands";
import type { ShellOp } from "../../ipc/commands/dto_skin_run";
import type { Message } from "../../stores/chat.store";
import type { Thread } from "../../stores/community.store";
import { communityState, setCommunityState } from "../../stores/community.store";
import { hydrateState } from "../../stores/hydrate";
import { setSkinSignals } from "../../stores/skin-signals.store";
import { addToast } from "../../stores/toast.store";
import { createCommunityWindowState } from "./state";

/// Orchestrating view-model hook for `CommunityWindow`. Owns the effects,
/// event handlers, and Veilid subscription lifecycle on top of the signals
/// and memos from `createCommunityWindowState`. Runs inside the component
/// owner context so `createEffect`/`onMount`/`onCleanup` are valid here.
export function useCommunityWindow() {
  const s = createCommunityWindowState();
  const [communitiesLoading, setCommunitiesLoading] = createSignal(true);
  const {
    getCommunityFromUrl,
    getChannelFromUrl,
    selectedCommunityId,
    setSelectedCommunityId,
    selectedChannelId,
    setSelectedChannelId,
    activeCommunity,
    activeChannel,
    channelMessages,
    gameServers,
    gameNameCache,
    setGameNameCache,
    setShowWelcomeForCommunity,
    setActiveThread,
    setShowEvents,
    setShowServers,
    setRightPanel,
    rightPanel,
    setReplyTo,
    setEditState,
    setHasMoreOlder,
    setPins,
    hasMoreOlder,
    isLoadingOlder,
    setIsLoadingOlder,
    createThreadTarget,
    setCreateThreadTarget,
    setSearchInitialChannel,
    setShowSearch,
  } = s;

  // Resolve game names for sidebar servers
  createEffect(() => {
    const servers = gameServers();
    const cache = gameNameCache();
    for (const s of servers) {
      if (s.gameId.match(/^\d+$/) && !cache.has(s.gameId)) {
        commands.getGameName(parseInt(s.gameId, 10)).then((name) => {
          if (name) {
            setGameNameCache((prev) => {
              const next = new Map(prev);
              next.set(s.gameId, name);
              return next;
            });
          }
        });
      }
    }
  });

  // A live withdrawal invalidates the history already shown for this channel.
  createEffect(
    on([selectedChannelId, () => activeCommunity()?.withdrawn?.op], ([channelId]) => {
      if (channelId) {
        void handleLoadChannelMessages(channelId, 50);
      }
    })
  );

  createEffect(() => {
    const communityId = selectedCommunityId();
    const channel = activeChannel();
    if (communityId && channel?.type === "forum" && !s.joinWithdrawn()) {
      void handleLoadChannelThreads(communityId, channel.id);
    }
  });

  createEffect(() => {
    const community = activeCommunity();
    if (!community || community.withdrawn) return;
    if (community.onboardingComplete && community.welcomeScreen) {
      setShowWelcomeForCommunity(community.id);
    }
  });

  createEffect(
    on(s.joinWithdrawn, (reason) => {
      if (!reason) return;
      setShowServers(false);
      setShowEvents(false);
      setShowWelcomeForCommunity(null);
      setRightPanel("members");
      setActiveThread(null);
      setPins([]);
      s.setEditingTopic(false);
      setShowSearch(false);
    })
  );

  // Our typing, per composer edit (plan E3.4 S9): the Host re-sends,
  // throttles and stops it, and ends it when the message goes out.
  function handleDraftChanged(body: string): void {
    const communityId = selectedCommunityId();
    const channelId = selectedChannelId();
    if (!communityId || !channelId) return;
    void handleSendChannelTyping(communityId, channelId, body.trim().length > 0);
  }

  function handleSelectCommunity(id: string) {
    setSelectedCommunityId(id);
    storeSyncSelectCommunity(id);
    const community = communityState.communities[id];
    if (community?.channels.length) {
      const firstText = community.channels.find(
        (c) => c.type === "text" || c.type === "announcement" || c.type === "forum"
      );
      if (firstText) {
        setSelectedChannelId(firstText.id);
        storeSyncSelectChannel(firstText.id);
      }
    }
    setActiveThread(null);
    setShowEvents(false);
    setShowServers(false);
    setShowWelcomeForCommunity(null);
    setRightPanel("members");
    if (community?.withdrawn) return;
    handleLoadGameServers(id);
    handleLoadEvents(id);
    void handleLoadOnboardingConfig(id);
    void handleLoadWelcomeScreen(id);
  }

  function handleSelectChannel(id: string) {
    setSelectedChannelId(id);
    storeSyncSelectChannel(id);
    setReplyTo(null);
    setEditState(null);
    setActiveThread(null);
    // A channel click leaves the events panel and the server list, which
    // otherwise cover the channel it selects.
    setShowEvents(false);
    setShowServers(false);
    setShowWelcomeForCommunity(null);
    setRightPanel("members");
    setHasMoreOlder(true);
  }

  async function handleTogglePins(): Promise<void> {
    if (s.withdrawalDenied("viewPins")) return;
    if (rightPanel() === "pins") {
      setRightPanel("members");
      return;
    }
    const communityId = selectedCommunityId();
    const channelId = selectedChannelId();
    if (!communityId || !channelId) return;
    const result = await handleGetChannelPins(communityId, channelId);
    if (
      s.withdrawalDenied("viewPins") ||
      selectedCommunityId() !== communityId ||
      selectedChannelId() !== channelId
    )
      return;
    setPins(result);
    setRightPanel("pins");
  }

  function handleToggleThreadList(): void {
    if (rightPanel() === "threadList") {
      setRightPanel("members");
      return;
    }
    const communityId = selectedCommunityId();
    const channelId = selectedChannelId();
    if (communityId && channelId) {
      handleLoadChannelThreads(communityId, channelId);
      setRightPanel("threadList");
    }
  }

  function handleToggleMembers(): void {
    // Toggle: clicking the members button when the members panel is
    // already active collapses the right rail entirely (`null`); from
    // any other panel it switches to members. Mirrors the toggle
    // semantics of `handleTogglePins` / `handleToggleThreadList`.
    setRightPanel(rightPanel() === "members" ? null : "members");
  }

  // An open thread the Host stops listing (deleted, or our access to it
  // lost) closes its panel with the reason, rather than showing the old copy.
  createEffect(() => {
    if (s.openedThread() && !s.activeThread()) {
      handleCloseThread();
      addToast("This thread is no longer available.", "info");
    }
  });

  function handleOpenThread(thread: Thread): void {
    setActiveThread(thread);
    setRightPanel("thread");
    handleLoadThreadMessages(selectedCommunityId(), thread.id, 100);
  }

  function handleCloseThread(): void {
    setActiveThread(null);
    setCommunityState("activeThread", null);
    setRightPanel("members");
  }

  async function handleArchiveActiveThread(communityId: string, threadId: string): Promise<void> {
    await handleArchiveThread(communityId, threadId);
    if (s.activeThread()?.id === threadId) {
      handleCloseThread();
    }
  }

  function openCreateThreadModal(starterMessageId: string): void {
    setCreateThreadTarget({
      starterMessageId,
      initialName: "",
    });
  }

  async function handleSubmitCreateThread(name: string, autoArchiveSeconds: number): Promise<void> {
    const target = createThreadTarget();
    if (!target) return;
    const { handleCreateThread } = await import("../../actions/community.actions");
    const threadId = await handleCreateThread(
      selectedCommunityId(),
      selectedChannelId(),
      name,
      target.starterMessageId,
      undefined,
      autoArchiveSeconds
    );
    if (!threadId) {
      throw new Error("Failed to create thread");
    }
    const thread = (communityState.channelThreads[selectedChannelId()] ?? []).find(
      (item) => item.id === threadId
    );
    if (thread) {
      handleOpenThread(thread);
    }
    setCreateThreadTarget(null);
  }

  async function handleLoadOlder(): Promise<void> {
    const communityId = selectedCommunityId();
    const channelId = selectedChannelId();
    if (!communityId || !channelId || isLoadingOlder() || !hasMoreOlder()) return;

    const msgs = channelMessages();
    if (msgs.length === 0) return;
    const oldest = msgs[0];

    setIsLoadingOlder(true);
    try {
      const hasMore = await handleLoadOlderMessages(communityId, channelId, oldest.timestamp, 50);
      setHasMoreOlder(hasMore);
    } finally {
      setIsLoadingOlder(false);
    }
  }

  function handleReply(message: Message): void {
    setReplyTo({
      senderName: message.isOwn
        ? (activeCommunity()?.myDisplayName ?? "Member")
        : s.memberName(message.senderId),
      body: message.body,
      messageId: message.serverMessageId,
    });
  }

  function handleChannelSend(channelId: string, body: string, replyToId?: string): void {
    handleSendChannelMessage(channelId, body, replyToId);
  }

  function channelHeaderIcon(): GlyphName {
    const ch = activeChannel();
    if (ch?.type === "announcement") return "megaphone";
    return "chat";
  }

  function handleJumpToMessage(messageId: string): void {
    const el = document.querySelector(`[data-message-id="${messageId}"]`);
    if (el) {
      el.scrollIntoView({ behavior: "smooth", block: "center" });
      el.classList.add("message-highlight");
      setTimeout(() => el.classList.remove("message-highlight"), 1500);
    }
  }

  const unlisteners: Promise<UnlistenFn>[] = [];
  const [streamReady, setStreamReady] = createSignal(false);

  onMount(async () => {
    unlisteners.push(initVoiceEventListener());
    unlisteners.push(subscribeCommunityPresenceEvents());
    unlisteners.push(subscribeCommunityEventDispatcher());
    unlisteners.push(subscribeCommunityVoiceEvents());
    // The window's skin signals (plan SKW1): its pack frame follows them
    // like a chat window's, focus included.
    unlisteners.push(subscribeSkinSignals(setSkinSignals));
    // An open window asked to show a channel of its community (plan E7.2 A).
    unlisteners.push(
      subscribeCommunityFocusChannel((channel) => {
        const id = selectedCommunityId();
        if (communityState.communities[id]?.channels.some((c) => c.id === channel))
          handleSelectChannel(channel);
      })
    );
    await startEventStream(() => void hydrateState());
    setStreamReady(true);
    await hydrateState();
    setCommunitiesLoading(false);

    // After hydration, auto-select community from URL or pick the first available
    const urlId = getCommunityFromUrl();
    if (urlId && communityState.communities[urlId]) {
      handleSelectCommunity(urlId);
      // Opened on a channel (the skin's Show Voice, plan E7.2 A): that one.
      const urlChannel = getChannelFromUrl();
      if (
        urlChannel &&
        communityState.communities[urlId].channels.some((c) => c.id === urlChannel)
      ) {
        handleSelectChannel(urlChannel);
      }
    } else {
      const ids = Object.keys(communityState.communities);
      if (ids.length > 0) {
        handleSelectCommunity(ids[0]);
      }
    }

    // Architecture §23 — global Cmd/Ctrl-F opens the message search overlay.
    window.addEventListener("keydown", searchShortcutHandler);
  });

  function searchShortcutHandler(e: KeyboardEvent): void {
    if (s.leftReason() || s.withdrawalDenied("searchCommunity")) return;
    // Architecture §23 — accept both Cmd/Ctrl-F (legacy chat-app
    // muscle memory) and Cmd/Ctrl-K (Slack/Linear-style command
    // palette key) so users land on the search overlay regardless of
    // which mental model they bring.
    const key = e.key.toLowerCase();
    const isShortcut = (e.metaKey || e.ctrlKey) && (key === "f" || key === "k");
    if (isShortcut) {
      e.preventDefault();
      setSearchInitialChannel(selectedChannelId() || null);
      setShowSearch(true);
    }
  }

  // The window's skin selection (plan E7.7 HSC1): its community and the
  // channel it shows, on open and on every change, so the pack's Call,
  // Mute, Join and Profile act on this community and are drawn disabled
  // with the Host's reason when they cannot. The SERVERS list selects no
  // row (each row has its own Join), so the server is none: the Host's
  // Join takes the first listed.
  createEffect(() => {
    const community = selectedCommunityId();
    if (!community || !streamReady()) return;
    void sendSkinSelection({
      kind: "community",
      // Leaving drops the Host's community view. Refresh the pack's
      // capability signals and clear the now-stale channel selection.
      arg: {
        community,
        channel: s.leftReason() ? null : selectedChannelId() || null,
        server: null,
      },
    });
  });

  // What the Host maps a community window's presses to (plan E7.7 HSC1):
  // Call / Host Voice joins the community's voice channel, Profile opens
  // this community's info (its settings panel); Mute is the shared
  // muteOps, and Join is the Host's own (a game launch through the intent
  // dialog), with no shell op.
  const communityOps = (op: ShellOp): boolean => {
    if (op.kind === "call" && op.arg.kind === "joinVoice") {
      void handleJoinVoice(op.arg.arg.channel, op.arg.arg.community);
      return true;
    }
    if (op.kind === "openCommunityInfo") {
      if (op.arg.community === selectedCommunityId()) s.setShowSettings(true);
      return true;
    }
    return false;
  };
  const unregisterRunners = [communityOps, muteOps, popupOps].map((run) =>
    registerShellRunner(run)
  );

  onCleanup(() => {
    for (const p of unlisteners) {
      p.then((unlisten) => unlisten());
    }
    for (const off of unregisterRunners) off();
    window.removeEventListener("keydown", searchShortcutHandler);
  });

  return {
    ...s,
    communitiesLoading,
    handleDraftChanged,
    handleSelectCommunity,
    handleSelectChannel,
    handleTogglePins,
    handleToggleThreadList,
    handleToggleMembers,
    handleOpenThread,
    handleCloseThread,
    handleArchiveActiveThread,
    openCreateThreadModal,
    handleSubmitCreateThread,
    handleLoadOlder,
    handleReply,
    handleChannelSend,
    channelHeaderIcon,
    handleJumpToMessage,
  };
}

export type CommunityVm = ReturnType<typeof useCommunityWindow>;
