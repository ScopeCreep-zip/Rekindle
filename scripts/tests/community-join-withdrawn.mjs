import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { after, before, test } from "node:test";
import { JSDOM } from "jsdom";
import { renderToString } from "solid-js/web";
import { createServer } from "vite";
import solid from "vite-plugin-solid";

const members = new URL("../../src/handlers/community/dispatcher_members.ts", import.meta.url);
const governance = new URL("./dispatcher_governance.ts", members);
const communityStore = new URL("../../stores/community.store.ts", members);
const deviceStore = new URL("../../stores/device_reenrol.store.ts", members);

// Load the reducers and Solid stores directly. Stub unrelated window effects
// so no Tauri webview is required.
const stubs = {
  "../../actions/community/events_threads": "export function handleLoadChannelThreads() {}",
  "../../actions/community/invites": "export function handleListCommunityInvites() {}",
  "../../actions/community/lifecycle": `
    export function handleLoadAutoModRules() {}
    export function handleLoadExpressions() {}
    export function handleResolveCommunityImageDataUrls() {}
  `,
  "../../ipc/commands": `
    let details;
    export const commands = { getCommunityDetails: async () => details };
    export function setDetails(value) { details = value; }
  `,
  "../../stores/toast.store": `
    export const toasts = [];
    export function addToast(message, type) { toasts.push({ message, type }); }
  `,
  "../../utils/transformers": `
    export function transformChannel(channel) { return { ...channel, type: channel.channelType }; }
    export function transformMember() {}
  `,
  "./community_reread": "export function rereadCommunity() {} export function withCommunity(_id, apply) { apply(); }",
  "./members_refresh": `
    export function refreshCommunityMembers() {}
    export function refreshForUnlistedMember() {}
  `,
};

const resolver = registerHooks({
  resolve(specifier, context, next) {
    if (context.parentURL === members.href || context.parentURL === governance.href) {
      if (Object.hasOwn(stubs, specifier)) {
        return {
          url: `data:text/javascript,${encodeURIComponent(stubs[specifier])}`,
          shortCircuit: true,
        };
      }
    }
    if (
      (context.parentURL === members.href ||
        context.parentURL === governance.href ||
        context.parentURL === deviceStore.href ||
        context.parentURL === communityStore.href) &&
      specifier.startsWith(".")
    ) {
      return next(new URL(`${specifier}.ts`, context.parentURL).href, context);
    }
    return next(specifier, context);
  },
});

const { reduceSubscriptionMembership } = await import(members.href);
const { setDetails } = await import(
  `data:text/javascript,${encodeURIComponent(stubs["../../ipc/commands"])}`
);
const { toasts } = await import(
  `data:text/javascript,${encodeURIComponent(stubs["../../stores/toast.store"])}`
);
const { communityState, setCommunityState } = await import(communityStore.href);
resolver.deregister();
const { postingDisabledReason } = await import(
  "../../src/windows/community_window/postingDisabledReason.ts"
);
let vite;
let MessageInput;
let CommunityDeviceStatus;
let CommunityMainPane;
let GovernancePublicationStatus;
let viewStore;
let SkinTreeWindow;
let setSkinSignals;
let dom;

before(async () => {
  vite = await createServer({
    configFile: false,
    plugins: [
      {
        name: "test-skin-glyph",
        enforce: "pre",
        resolveId(source) {
          if (source.endsWith("/common/SkinGlyph")) return "\0test-skin-glyph";
        },
        load(id) {
          if (id === "\0test-skin-glyph") return "export default () => null";
        },
      },
      solid({ ssr: true }),
    ],
    optimizeDeps: { noDiscovery: true, include: [] },
    server: { middlewareMode: true, watch: null, ws: false },
  });
  ({ default: MessageInput } = await vite.ssrLoadModule("/src/components/chat/MessageInput.tsx"));
  ({ default: CommunityDeviceStatus } = await vite.ssrLoadModule(
    "/src/components/community/CommunityDeviceStatus.tsx"
  ));
  ({ default: CommunityMainPane } = await vite.ssrLoadModule(
    "/src/windows/community_window/CommunityMainPane.tsx"
  ));
  ({ default: GovernancePublicationStatus } = await vite.ssrLoadModule(
    "/src/components/community/GovernancePublicationStatus.tsx"
  ));
  viewStore = await vite.ssrLoadModule("/src/stores/community.store.ts");
  ({ default: SkinTreeWindow } = await vite.ssrLoadModule(
    "/src/components/skin-tree/SkinTreeWindow.tsx"
  ));
  ({ setSkinSignals } = await vite.ssrLoadModule("/src/stores/skin-signals.store.ts"));
});

after(async () => {
  await vite?.close();
  if (dom) {
    delete globalThis.document;
    dom.window.close();
  }
});

function renderMainPane(community) {
  const vm = {
    selectedCommunityId: () => community,
    activeCommunity: () => viewStore.communityState.communities[community],
    showServers: () => false,
    showEvents: () => false,
    shouldShowWelcome: () => false,
    activeChannel: () => undefined,
  };
  return renderToString(() => CommunityMainPane({ vm }));
}

function assertComposerBlocked(community, channel, reason, leftReason) {
  const disabledMessage = postingDisabledReason(community, channel, leftReason);
  assert.equal(disabledMessage, reason);
  const noticeId = leftReason ? "community-left-notice" : undefined;
  const html = renderToString(() =>
    MessageInput({
      label: "Message #general",
      communityId: "community",
      peerId: "general",
      sendButton: true,
      disabled: disabledMessage !== undefined,
      disabledMessage,
      disabledNoticeId: noticeId,
      onSend() {},
    })
  );
  const composer = html.match(/<textarea\b[^>]*>/)?.[0];
  const buttons = html.match(
    /<button\b[^>]*class="message-input-(send|attach|mic|emoji)-btn[^"]*"[^>]*>/g
  );
  assert.equal(buttons?.length, 4);
  for (const control of [composer, ...buttons]) {
    assert.match(control, / disabled(?: |>)/);
    assert.ok(control.includes('aria-disabled="true"'));
    if (noticeId) {
      assert.ok(control.includes(`aria-describedby="${noticeId}"`));
      assert.ok(control.includes('data-disabled-by="shell"'));
      assert.doesNotMatch(control, / aria-description=/);
    } else {
      assert.ok(control.includes(`aria-description="${reason}"`));
    }
  }
  if (noticeId) {
    assert.doesNotMatch(composer, / placeholder=/);
    assert.ok(!html.includes(reason));
  } else {
    assert.ok(composer.includes(`placeholder="${reason}"`));
  }
}

test("the Host withdrawal ends the open window's key wait even if another key status arrives", () => {
  const community = "community-anchor";
  const status = { state: "pending", have: null, need: 1, sinceMs: 1000 };
  const keyEvent = { governance: { keyStatus: { community, status } } };
  const reasonText = "This invite has already been used. Ask for a new invite.";

  setCommunityState("communities", community, { id: community, channels: [] });
  reduceSubscriptionMembership(keyEvent);
  assert.deepEqual(communityState.communities[community].keyStatus, status);

  const op = "11".repeat(32);
  const refusal = `Posting is disabled. ${reasonText}`;
  const verdict = {
    governance: {
      opPublication: {
        community,
        op,
        state: { kind: "failed", reason: "the community's converged state refuses it" },
      },
    },
  };
  const unrelated = { kind: "failed", reason: "The topic change could not be published." };
  reduceSubscriptionMembership(verdict);
  setCommunityState("opPublications", community, "topic", unrelated);
  reduceSubscriptionMembership({
    membership: {
      joinWithdrawn: {
        community,
        reason: "INVITE_USED_UP",
        reasonText,
        op,
        postingDisabledReason: refusal,
        controls: { community: {}, channel: {}, actions: {} },
      },
    },
  });
  const row = communityState.communities[community];
  assert.equal(row.withdrawn.reasonText, reasonText);
  assertComposerBlocked(row, undefined, refusal);
  viewStore.setCommunityState("communities", community, { withdrawn: { op } });
  const publicationStatus = () =>
    renderToString(() => GovernancePublicationStatus({ communityId: community }));
  function assertOnlyUnrelatedFailure() {
    viewStore.setCommunityState(
      "opPublications",
      community,
      communityState.opPublications[community]
    );
    const notices = publicationStatus();
    assert.doesNotMatch(notices, /converged state refuses it/);
    assert.equal(notices.match(/Change not applied:/g)?.length, 1);
    assert.match(notices, /The topic change could not be published/);
  }
  assertOnlyUnrelatedFailure();
  reduceSubscriptionMembership(verdict);
  assertOnlyUnrelatedFailure();
  assert.equal(communityState.communities[community].keyStatus, null);

  reduceSubscriptionMembership(keyEvent);
  assert.equal(communityState.communities[community].keyStatus, null);
  reduceSubscriptionMembership({
    governance: {
      catchUp: {
        community,
        catchingUp: true,
        pending: [{ kind: "leave", label: "Leave" }],
        deviceReEnrol: { statusText: "This device is enrolled." },
      },
    },
  });
  assert.equal(row.catchUp, null);
  assert.equal(row.deviceReEnrol, null);
  viewStore.setCommunityState("communities", community, row);
  assert.doesNotMatch(renderMainPane(community), /community-device-enrol|This device is enrolled/);
});

test("a voluntary departure drops the row and publishes a terminal posting reason", () => {
  const community = "left-hall";
  const reason = "You left this community.";
  const beforeLeave = toasts.length;
  setCommunityState("communities", community, { id: community });
  reduceSubscriptionMembership({
    membership: { forgotten: { community, postingDisabledReason: reason } },
  });
  assert.equal(communityState.communities[community], undefined);
  assert.equal(toasts.length, beforeLeave);
  assert.equal(communityState.leftPostingReasons[community], reason);
  reduceSubscriptionMembership({ membership: { selfJoined: { community, name: "Left Hall" } } });
  assert.equal(communityState.leftPostingReasons[community], undefined);
});

test("the left composer dims every control and references the single departure notice", () => {
  const reason = "You left this community.";
  assertComposerBlocked(undefined, undefined, reason, reason);
});

test("the composer and Send share the Host's posting reason through device catch-up", () => {
  const community = "reenrol";
  const reason = "Re-enrol this device to post here.";
  const heldPostingReason = "You can post here once the waiting re-enrolment catches up.";
  const heldNotice = "A re-enrolment for this device is already waiting for catch-up.";
  const enrolled = {
    label: "Re-enrol this device",
    statusText: "This device is enrolled.",
    disabledReason: "This device is enrolled.",
    postingDisabledReason: null,
    notice: null,
  };
  const row = { id: community, deviceStatus: "enrolled", deviceReEnrol: { ...enrolled } };
  setCommunityState("communities", community, row);
  const blocked = () => postingDisabledReason(communityState.communities[community]);
  assert.equal(blocked(), undefined);
  const catchUp = (deviceReEnrol) =>
    reduceSubscriptionMembership({
      governance: { catchUp: { community, catchingUp: true, pending: [], deviceReEnrol } },
    });
  const needsReenrol = {
    ...enrolled,
    statusText: "This device can't post here until it is enrolled again.",
    disabledReason: null,
    postingDisabledReason: reason,
    notice: {
      text: "This device can't post here until it is enrolled again.",
      tone: "danger",
      actionAvailable: true,
    },
  };
  catchUp(needsReenrol);
  assertComposerBlocked(communityState.communities[community], undefined, reason);
  const mainPane = () => {
    viewStore.setCommunityState("communities", community, communityState.communities[community]);
    return renderMainPane(community);
  };
  const available = mainPane();
  assert.match(available, /community-device-needs-reenrol/);
  assert.match(
    available,
    /class="form-btn-secondary community-device-enrol" aria-disabled="false"/
  );
  catchUp({
    ...needsReenrol,
    disabledReason: heldNotice,
    postingDisabledReason: heldPostingReason,
    notice: { text: heldNotice, tone: "normal", actionAvailable: false },
  });
  assertComposerBlocked(communityState.communities[community], undefined, heldPostingReason);
  const status = mainPane();
  assert.match(status, /class="form-btn-secondary community-device-enrol" disabled /);
  assert.match(status, /aria-disabled="true"/);
  assert.match(status, /aria-describedby="community-device-status-notice"/);
  assert.match(
    status,
    /id="community-device-status-notice"[^>]*>A re-enrolment for this device is already waiting for catch-up\./
  );
  assert.doesNotMatch(status, /community-device-needs-reenrol/);
  assert.ok(!status.includes(needsReenrol.statusText));
  catchUp(enrolled);
  assert.equal(blocked(), undefined);
  assert.doesNotMatch(mainPane(), /community-device-status|community-device-enrol/);
});

test("the community main pane renders a device row only with a Host notice", () => {
  const community = "enrolled";
  viewStore.setCommunityState("communities", community, {
    id: community,
    deviceStatus: "enrolled",
    deviceReEnrol: {
      label: "Re-enrol this device",
      statusText: "This device is enrolled.",
      disabledReason: "This device is enrolled.",
      postingDisabledReason: null,
      notice: null,
    },
  });
  const html = renderMainPane(community);
  assert.match(html, /class="community-main"/);
  assert.doesNotMatch(html, /community-device-status|community-device-enrol/);
  const settings = renderToString(() => CommunityDeviceStatus({ communityId: community }));
  assert.match(settings, /id="community-device-status-settings">This device is enrolled\./);
  assert.match(settings, /class="form-btn-secondary community-device-enrol" disabled /);
});

test("all other posting blocks use the supplied reason", () => {
  for (const community of [
    { removed: { postingDisabledReason: "removed", banned: false } },
    { removed: { postingDisabledReason: "banned", banned: true } },
    { keyStatus: { postingDisabledReason: "missing key", state: "pending" } },
  ]) {
    assertComposerBlocked(
      community,
      undefined,
      (community.removed ?? community.keyStatus).postingDisabledReason
    );
  }
  for (const reason of ["permission denied", "Send Messages is off", "read only"]) {
    assertComposerBlocked({}, { denied: { sendMessages: reason } }, reason);
  }
});

test("refreshing the channel table keeps the Host's posting refusal", async () => {
  const community = "read-only-channel";
  const reason = "Send Messages is turned off for you in this channel.";
  const channel = {
    id: "general",
    name: "General",
    denied: { sendMessages: reason },
    unreadCount: 3,
  };
  setCommunityState("communities", community, { id: community, channels: [channel] });
  setDetails([
    {
      id: community,
      name: "Town Hall",
      channels: [{ ...channel, name: "Lobby", channelType: "text" }],
      denied: {},
    },
  ]);
  const row = communityState.communities[community];
  reduceSubscriptionMembership({
    governance: { channelsChanged: { community, channels: [{ ...channel, name: "Lobby" }] } },
  });
  assertComposerBlocked(row, row.channels[0], reason);
  await Promise.resolve();
  assert.equal(row.channels[0].name, "Lobby");
  assert.equal(row.channels[0].unreadCount, 3);
  assertComposerBlocked(row, row.channels[0], reason);
});

test("skin buttons retain their roles and describe the Host's withdrawal refusal", () => {
  dom = new JSDOM();
  globalThis.document = dom.window.document;
  const reason = "This invite has already been used. Ask for a new invite.";
  const buttons = [
    ["Call", "hostVoiceChat"],
    ["Mute", "muteSelf"],
    ["Join", "joinFriend"],
    ["Profile", "viewProfile"],
    ["Unmute", "unmuteSelf"],
    ["Close", "close"],
  ];
  setSkinSignals({
    disabledReasons: {},
    cannot: [],
    communityActionRefusal: {
      actions: buttons.slice(0, 5).map(([, kind]) => ({ kind })),
      reason,
    },
  });
  const html = renderToString(() =>
    SkinTreeWindow({
      shell: {
        window: "community",
        menus: { menus: [] },
        root: buttons.map(([label, kind]) => ({
          id: kind,
          role: { kind: "button" },
          label: kind === "unmuteSelf" ? undefined : { text: label },
          disabledBy: kind === "unmuteSelf" ? "pack" : "shell",
          triggers: [{ on: { kind: "click" }, run: { kind } }],
        })),
      },
      views: () => null,
      communities: () => null,
    })
  );
  for (const [label, kind] of buttons) {
    const button = html.match(new RegExp(`<div[^>]*data-skin-action="${kind}"[^>]*>`))?.[0];
    assert.ok(button, label);
    assert.match(button, /role="button"/);
    if (kind === "close") {
      assert.doesNotMatch(button, /aria-disabled/);
      continue;
    }
    assert.match(button, /aria-disabled="true"/);
    assert.match(button, /class="skin-tree-button\s*"/);
    if (kind === "unmuteSelf") {
      assert.match(button, /data-disabled-by="pack"/);
      assert.doesNotMatch(button, /data-skin-disabled-colour/);
    } else {
      assert.match(button, /data-skin-disabled-colour/);
    }
    assert.ok(button.includes(`title="${reason}"`));
    const id = button.match(/aria-describedby="([^"]+)"/)?.[1];
    assert.ok(id, `${label} needs a description`);
    assert.match(html, new RegExp(`id="${id}"[^>]*>${reason}`));
  }
});

test("withdrawn controls remain rendered with the Host's reason and Leave stays enabled", async () => {
  const [{ default: Main }, { default: Sidebar }, { default: Right }, { deniedFor }] =
    await Promise.all([
      vite.ssrLoadModule("/src/windows/community_window/CommunityMainPane.tsx"),
      vite.ssrLoadModule("/src/windows/community_window/CommunitySidebar.tsx"),
      vite.ssrLoadModule("/src/windows/community_window/CommunityRightPanel.tsx"),
      vite.ssrLoadModule("/src/utils/denied.ts"),
    ]);
  const reason = "This invite has already been used. Ask for a new invite.";
  const channel = { id: "general", name: "General", type: "text" };
  const community = {
    id: "community",
    name: "Hall",
    channels: [channel],
    categories: [],
    members: [],
    roles: [],
    membersState: { withdrawn: reason },
    denied: {},
    withdrawn: {
      reasonText: reason,
      controls: {
        community: { manageChannels: reason, setTopic: reason },
        actions: { settings: reason, searchMembers: reason },
      },
    },
  };
  const vm = {
    activeCommunity: () => community,
    activeChannel: () => channel,
    selectedCommunityId: () => community.id,
    selectedChannelId: () => channel.id,
    joinWithdrawn: () => reason,
    denied: (cap) => deniedFor(community, cap),
    withdrawalDenied: (action) => community.withdrawn.controls.actions[action] ?? null,
    showServers: () => false,
    showEvents: () => false,
    shouldShowWelcome: () => false,
    channelHeaderIcon: () => "chat",
    editingTopic: () => false,
    rightPanel: () => "members",
    pins: () => [],
    activeThreadCount: () => 0,
    replyTo: () => null,
    editState: () => null,
    canBypassSlowmode: () => false,
    isForumChannel: () => false,
    isStageChannel: () => false,
    isVoiceChannel: () => false,
    gameServers: () => [],
    sidebarServersExpanded: () => false,
    sidebarEventsExpanded: () => false,
  };
  for (const id of Object.keys(viewStore.communityState.communities)) {
    viewStore.setCommunityState("communities", id, undefined);
  }
  viewStore.setCommunityState("communities", community.id, community);
  viewStore.setCommunityState("withdrawnChannelMessages", channel.id, reason);
  const main = renderToString(() => Main({ vm }));
  const sidebar = renderToString(() => Sidebar({ vm }));
  const right = renderToString(() => Right({ vm }));
  for (const [html, tag, selector] of [
    [main, "button", "channel-topic"],
    [sidebar, "button", "community-settings-btn"],
    [sidebar, "button", "channel-create-category-btn"],
    [right, "input", "member-search-input"],
  ]) {
    const control = html.match(new RegExp(`<${tag}[^>]*class="[^"]*${selector}[^"]*"[^>]*>`))?.[0];
    assert.ok(control, selector);
    assert.match(control, /aria-disabled="true"/, selector);
    assert.ok(control.includes(`title="${reason}"`), selector);
    assert.match(control, /aria-describedby="join-withdrawn"/, selector);
  }
  const leave = sidebar.match(
    /<button[^>]*class="community-leave-btn"[^>]*>[^<]*(?:<!--.*?-->)? Leave<\/button>/
  )?.[0];
  assert.ok(leave, "Leave remains present");
  assert.doesNotMatch(leave, /disabled/);
});


test("withdrawal preserves channel controls and local navigation", async () => {
  const [{ default: Main }, { default: Sidebar }] = await Promise.all([
    vite.ssrLoadModule("/src/windows/community_window/CommunityMainPane.tsx"),
    vite.ssrLoadModule("/src/windows/community_window/CommunitySidebar.tsx"),
  ]);
  const reason = "Membership is required.";
  const channel = { id: "retained-channel", name: "Retained channel", denied: {
    createPublicThreads: reason, sendInThreads: reason,
  } };
  const community = { id: "retained", channels: [channel], categories: [], members: [] };
  const vm = {
    activeCommunity: () => community,
    activeChannel: () => channel,
    selectedCommunityId: () => community.id,
    selectedChannelId: () => channel.id,
    joinWithdrawn: () => reason,
    withdrawalDenied: (action) => action === "joinVoice" ? reason : null,
    denied: () => null,
    showServers: () => false,
    showEvents: () => false,
    shouldShowWelcome: () => false,
    channelHeaderIcon: () => "chat",
    editingTopic: () => false,
    rightPanel: () => "members",
    pins: () => [],
    activeThreadCount: () => 0,
    replyTo: () => null,
    editState: () => null,
    canBypassSlowmode: () => false,
    isForumChannel: () => channel.type === "forum",
    isStageChannel: () => channel.type === "stage",
    isVoiceChannel: () => false,
    isConnectedToActiveStage: () => false,
    activeVoiceChannelState: () => undefined,
    canManageMessages: () => false,
    requestToSpeakDenied: () => reason,
    gameServers: () => [],
    sidebarServerList: () => [],
    sidebarServersExpanded: () => true,
    sidebarEventsExpanded: () => false,
  };
  channel.type = "forum";
  assert.match(renderToString(() => Main({ vm })), /class="forum-channel-new-post-btn"[^>]*disabled/);
  channel.type = "stage";
  assert.match(renderToString(() => Main({ vm })), /class="stage-panel-join-btn[^"]*"[^>]*disabled/);
  const sidebar = renderToString(() => Sidebar({ vm }));
  const allServers = sidebar.match(/<button[^>]*class="sidebar-section-more[^"]*"[^>]*>\s*All servers\s*<\/button>/)?.[0];
  assert.ok(allServers);
  assert.doesNotMatch(allServers, /disabled/);
});
