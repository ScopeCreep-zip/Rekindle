import assert from "node:assert/strict";
import { formatWithOptions } from "node:util";
import { JSDOM } from "jsdom";

const ownKey = "11".repeat(32);
const peerKey = "22".repeat(32);
const groupId = "33".repeat(16);
const communityId = "44".repeat(16);
const channelId = "55".repeat(16);
const friend = {
  publicKey: peerKey,
  displayName: "Dev Probe Friend",
  groupLabel: "Test Buddies",
  groupId: 1,
  status: "online",
  friendshipState: "accepted",
};
const identity = { publicKey: ownKey, displayName: "Dev Probe Account", fingerprint: "ABCD" };
const group = {
  groupId,
  name: "Dev Probe Room",
  pending: false,
  members: [
    { key: ownKey, label: "You" },
    { key: peerKey, label: friend.displayName },
  ],
};
const community = {
  id: communityId,
  name: "Dev Probe Community",
  myDisplayName: identity.displayName,
  myPermissions: "18446744073709551615",
  myChannelPermissions: { [channelId]: "18446744073709551615" },
  myPseudonymKey: ownKey,
  channels: [{ id: channelId, name: "dev-probe-channel", channelType: "text" }],
};
const member = {
  pseudonymKey: peerKey,
  displayName: friend.displayName,
  status: "online",
  roleIds: [],
  group: { kind: "online" },
  moderation: { manageRoles: null, timeout: null },
};
const selfMember = { ...member, pseudonymKey: ownKey, displayName: identity.displayName };
const href = "skin://localhost/route-test/tokens.css";
const popups = ["test menu", "test infoview"];
const skin = {
  id: "builtin:test",
  base: "dark",
  tokensHref: href,
  images: [],
  shells: popups.map((name) => ({
    window: "main",
    popup: { name },
    images: [],
    menus: { menus: [] },
    root: [
      { id: "popup-content", role: { kind: "decor" }, label: { text: name } },
      ...(name === "test infoview" ? [{ id: "info", role: { kind: "infoView" } }] : []),
    ],
  })),
};

const callCaps = [
  ["call", "Call", "hostVoiceChat"],
  ["join", "Join", "voiceChat"],
  ["leave", "Leave", "leaveVoiceChat"],
];
const groupShell = {
  window: "chat",
  images: [],
  menus: { menus: [] },
  root: [
    { id: "group-title", role: { kind: "chatTitle" } },
    ...callCaps.map(([id, text, capability]) => ({
      id,
      role: { kind: "decor" },
      label: { text },
      triggers: [
        {
          on: { kind: "app", arg: { kind: "can", arg: capability } },
          run: { kind: "showTile", arg: { kind: "this" } },
        },
        {
          on: { kind: "app", arg: { kind: "cannot", arg: capability } },
          run: { kind: "hideTile", arg: { kind: "this" } },
        },
      ],
    })),
  ],
};
const communityShell = {
  window: "community",
  images: [],
  menus: { menus: [] },
  root: [{ id: "community-slot", role: { kind: "slot", key: "chatArea" } }],
  reflow: { nodes: [{ id: "community-slot", section: "content", show: "mount" }] },
};

const skinCredits = { authors: [], contributors: [], url: null, licence: "noneStated" };
const settings = {
  profile: "Avatar",
  application: "Startup",
  appearance: "Skin",
  notifications: "Notifications",
  audio: "Audio Devices",
  video: "Camera",
  privacy: "Read Receipts",
  devices: "Paired devices",
  mobile: "Push relay registration",
  about: "Updates",
};

export const routes = [
  { path: "/buddy-list", selector: ".buddy-item", text: friend.displayName },
  { path: "/login", selector: ".account-bubble-name", text: identity.displayName },
  { path: `/chat?peer=${peerKey}`, selector: ".chat-window", text: friend.displayName },
  { path: `/chat?group=${groupId}`, selector: ".chat-window", text: group.name },
  { path: `/community?id=${communityId}`, selector: ".channel-item", text: "dev-probe-channel" },
  { path: "/community", selector: ".community-window", text: community.name },
  { path: "/settings", selector: ".settings-content", text: settings.profile },
  { path: `/profile?key=${peerKey}`, selector: ".profile-display-name", text: friend.displayName },
  { path: "/call?id=active", selector: ".active-call-peer-name", text: friend.displayName },
  { path: "/call?id=ended", selector: ".call-window-frame", text: "Call ended" },
  { path: "/skin-editor", selector: ".skin-editor-licence-field", text: "Licence" },
  ...popups.map((name) => ({
    path: `/popup/${encodeURIComponent(name)}`,
    selector: "[data-skin-node='popup-content']",
  })),
  { path: "/unknown", selector: ".empty-placeholder-title", text: "Nothing to show here" },
];

const hostReplies = {
  list_identities: [identity],
  lifecycle_current: "locked",
  get_identity: identity,
  get_friends: [friend],
  group_dm_list: [group],
  group_dm_messages: [],
  get_community_details: [community],
  get_community_members: [member, selfMember],
  get_pending_requests: [],
  get_outgoing_invites: [],
  get_bio: null,
  get_friend_bio: null,
  get_friend_game_totals: [],
  get_own_presence: { status: "online" },
  get_avatar: null,
  get_game_status: null,
  get_game_totals: [],
  get_hidden_games: [],
  get_game_servers: [],
  get_onboarding_config: {
    enabled: false,
    mode: "default",
    defaultChannels: [],
    questions: [],
    welcomeMessage: null,
    guideSteps: [],
  },
  lobby_get: null,
  get_safety_number: {
    peerKey,
    digits: "1".repeat(60),
    qrRows: [],
    verified: false,
    changed: false,
  },
  set_skin_selection: null,
  get_infoview: { sections: [] },
  get_favourite_servers: [],
  servers_view: { categories: [], refresh: { allowed: true } },
  transfer_list: [],
  get_message_history: [],
  get_unread_counts: [],
  get_events: [],
  get_channel_messages: [],
  get_welcome_screen: { description: "", channels: [] },
  get_co_creation: {
    invites: [{ anchor: communityId, peerKey, communityName: "Dev Probe Co-creation" }],
    creations: [],
  },
  get_community_successors: { offers: [] },
  list_automod_rules: [],
  list_expressions: [],
  list_community_blocks: [],
  list_skins: {
    skins: [{ id: skin.id, name: "Route skin", conforming: true, importedAt: null }],
    active: skin.id,
    login: skin.id,
    trial: null,
  },
  get_blocked_users: [],
  disappearing_get: { seconds: 0, presets: [] },
  mark_read: null,
  group_dm_mark_read: null,
  mark_channel_read: null,
  set_members_on_screen: null,
  skin_draft_start: {
    name: "Dev Probe Skin",
    description: "",
    author: "",
    license: "",
    base: "dark",
    contrast: "standard",
    tokens: {},
    regions: {},
    credits: skinCredits,
  },
  validate_skin_draft: {
    tokens: [],
    pairs: [],
    failures: [],
    regionSlots: [],
    tokensCss: "",
    authorRequired: null,
    exportable: false,
    license: { spdx: "MIT" },
    credits: skinCredits,
  },
};

const directReplies = {
  get_network_status: { isAttached: true },
  get_missed_calls: [],
  list_volunteered_relay_friends: [],
  list_received_relay_offers: [],
  get_preferences: {
    notificationsEnabled: true,
    notificationSound: true,
    gameDetectionEnabled: true,
    autoStart: false,
    startMinimized: false,
    autoAwayMinutes: 0,
    inputDevice: null,
    outputDevice: null,
    videoDeviceId: null,
    videoDeviceLabel: null,
  },
  list_audio_devices: { inputDevices: [], outputDevices: [] },
  list_push_relay_registrations: [],
  get_quiet_hours: { enabled: false, startHour: 22, endHour: 7, timezone: "UTC" },
  get_do_not_disturb: false,
  get_link_previews_enabled: true,
  ensure_personal_sync_record: "test-sync-record",
  native_video_capture_available: true,
  list_native_video_devices: [],
  read_paired_devices: { devices: [] },
};

function installNativeMock(window, path, unexpected, initialSkin, finish) {
  let callbackId = 0;
  const callbacks = new Map();
  let stream;
  let index = 0;
  let history = [];
  let historyReads = 0;
  let skinHref = href;
  let layoutRevision = 1;
  let layoutMode = "authored";
  const layoutSnapshot = () => ({
    mode: layoutMode,
    viewport: [0, 0],
    key: {
      skinContentKey: skinHref,
      surfaceIncarnation: "1",
      documentEpoch: "1",
      geometryRevision: String(layoutRevision),
      scale: 1,
    },
  });
  const friendSelection = Promise.withResolvers();
  let friendSelected = false;
  const ok = (value) => ({ value, undo: null });
  const openSearch = (scope) => ok({ kind: "shell", arg: { kind: "openSearch", arg: { scope } } });
  function runSkinAction(args) {
    if (args.node === "menu-tool") {
      return ok({ kind: "shell", arg: { kind: "openPanel", arg: "shortcuts" } });
    }
    if (args.node === "ChatSearch") {
      if (!friendSelected) return ok(null);
      return openSearch({ kind: "conversation", arg: { conversationId: peerKey } });
    }
    if (args.action.kind === "downloadInfo") {
      return args.view === "files" ? openSearch({ kind: "files" }) : ok([]);
    }
    if (args.action.kind === "searchFor") {
      return openSearch({ kind: args.view === "servers" ? "servers" : "friends" });
    }
    unexpected.add(args.action.kind);
    throw new Error(`Unexpected skin action ${args.action.kind}`);
  }
  const label = path.split(/[/?]/)[1];
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label }, currentWebview: { label } },
    transformCallback(callback) {
      callbacks.set(++callbackId, callback);
      return callbackId;
    },
    unregisterCallback(id) {
      callbacks.delete(id);
    },
    async invoke(command, args) {
      if (command === "get_message_history") {
        historyReads++;
        return ok(history);
      }
      if (command === "set_skin_selection" && path.startsWith("/chat?peer")) {
        await friendSelection.promise;
        friendSelected = args.selection?.arg.publicKey === peerKey;
        return ok(null);
      }
      if (Object.hasOwn(hostReplies, command)) return { value: hostReplies[command], undo: null };
      if (Object.hasOwn(directReplies, command)) return directReplies[command];
      switch (command) {
        case "plugin:event|listen":
          return ++callbackId;
        case "plugin:event|unlisten":
          return;
        case "subscribe_events":
          stream = callbacks.get(args.channel.id);
          return;
        case "run_skin_action":
          return runSkinAction(args);
        case "send_typing":
          return ok(null);
        case "local_search":
          return ok({
            hits: [{ kind: "message", arg: { body: args.query, timestamp: Date.now() } }],
          });
        case "get_skin":
          return { value: await initialSkin, undo: null };
        case "finish_skin_apply":
          finish({
            ...args,
            treeMounted: window.document.querySelector(".skin-tree") !== null,
            openingCleared: window.document.documentElement.dataset.skinOpening === undefined,
          });
          return;
        case "get_active_call":
          return args.callId === "active"
            ? {
                callId: args.callId,
                peerKey,
                displayName: friend.displayName,
                connected: true,
                kind: "audio",
                expiresAtMs: Date.now() + 60_000,
              }
            : null;
        case "wait_skin_open":
          return new Promise(() => {});
        case "start_skin_apply":
          return "route-attempt";
        case "skin_layout":
          return layoutSnapshot();
        default:
          unexpected.add(command);
          throw new Error(`Unexpected native call ${command}`);
      }
    },
  };
  const emit = (channel, payload) => {
    assert.ok(stream, "the webview opens its event stream");
    stream({ index: index++, message: { channel, payload, cursor: null } });
  };
  return {
    emit,
    historyReads: () => historyReads,
    acknowledgeFriendSelection: friendSelection.resolve,
    setHistory(rows) {
      history = rows;
    },
    switchSkin(next) {
      skinHref = next.tokensHref;
      layoutRevision++;
      emit("skin-event", { system: { skinChanged: { skin: next } } });
      emit("skin-layout-event", layoutSnapshot());
    },
    setLayout(mode) {
      layoutMode = mode;
      layoutRevision++;
      emit("skin-layout-event", layoutSnapshot());
    },
  };
}

export async function exerciseRoute(entry, path) {
  const { window } = new JSDOM('<div id="root"></div>', {
    url: `https://tauri.localhost${path}`,
    pretendToBeVisual: true,
  });
  const { document } = window;
  window.scrollTo = () => {};
  const diagnostics = [];
  const unexpected = new Set();
  let paint = true;
  for (const method of ["warn", "error"]) {
    console[method] = (...args) =>
      diagnostics.push(`console.${method} ${formatWithOptions({}, ...args)}\n${new Error().stack}`);
  }
  window.onerror = (message, _source, _line, _column, error) => {
    diagnostics.push(error?.stack ?? String(message));
    return true;
  };
  window.addEventListener("unhandledrejection", (event) => {
    diagnostics.push(event.reason?.stack ?? String(event.reason));
  });
  // Each route has its own worker, matching the app's separate webview globals.
  for (const key of [
    "Node",
    "NodeFilter",
    "Element",
    "HTMLElement",
    "HTMLInputElement",
    "HTMLAnchorElement",
    "HTMLTemplateElement",
    "SVGElement",
    "Text",
    "Comment",
    "DocumentFragment",
    "Event",
    "CustomEvent",
    "MouseEvent",
    "KeyboardEvent",
    "MutationObserver",
    "AbortController",
    "localStorage",
    "location",
  ])
    globalThis[key] = window[key];
  Object.assign(globalThis, {
    window,
    document,
    CSS: { escape: (value) => value.replace(/[^a-z0-9_-]/gi, "\\$&") },
    reportError: (error) =>
      window.dispatchEvent(new window.ErrorEvent("error", { error, message: error.message })),
    getComputedStyle: window.getComputedStyle.bind(window),
    requestAnimationFrame: (callback) => (paint ? window.requestAnimationFrame(callback) : 0),
    cancelAnimationFrame: window.cancelAnimationFrame.bind(window),
    ResizeObserver: class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
    IntersectionObserver: class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
    Image: class {
      async decode() {}
      removeAttribute() {}
    },
  });
  const initialSkin = Promise.withResolvers();
  const finished = Promise.withResolvers();
  const buddy = path === "/buddy-list";
  const directChat = path.startsWith("/chat?peer");
  const groupChat = path.startsWith("/chat?group");
  const communityWindow = path.startsWith("/community?");
  if (!buddy && !directChat) {
    const shell = groupChat ? groupShell : communityWindow ? communityShell : undefined;
    initialSkin.resolve(shell ? { ...skin, shells: [shell] } : skin);
  }
  const native = installNativeMock(window, path, unexpected, initialSkin.promise, finished.resolve);
  window.HTMLElement.prototype.scrollTo = () => {};
  window.HTMLElement.prototype.scrollIntoView = () => {};
  const beforeTimer = {
    id: 1,
    messageId: "before-timer",
    senderId: ownKey,
    body: "An earlier message",
    timestamp: Date.now(),
    isOwn: true,
    sendState: "delivered",
    historyGapThrough: null,
    expireSeconds: 0,
    expireAt: null,
    timerNoticeSeconds: null,
    replyToId: null,
  };
  if (directChat) native.setHistory([beforeTimer]);
  const appendToHead = document.head.appendChild.bind(document.head);
  document.head.appendChild = (element) => {
    const result = appendToHead(element);
    if (element.rel === "stylesheet") {
      queueMicrotask(() => element.dispatchEvent(new window.Event("load")));
    }
    return result;
  };

  function checkDiagnostics() {
    if (diagnostics.length) {
      assert.fail(`${diagnostics.join("\n\n")}\nNative calls without fixtures: ${[...unexpected]}`);
    }
  }

  async function waitFor(selector, text) {
    for (let attempt = 0; attempt < 250; attempt++) {
      if (diagnostics.some((message) => message.includes("[REACTIVITY_HALTED]")))
        checkDiagnostics();
      const match = [...document.querySelectorAll(selector)].find(
        (el) => text === undefined || el.textContent.includes(text)
      );
      if (match) return match;
      await new Promise((resolve) => setTimeout(resolve, 20));
    }
    assert.fail(
      `Missing ${selector} ${text ?? ""}. Native calls without fixtures: ${[...unexpected]}
${diagnostics.join("\n\n")}`
    );
  }

  async function closeAndCheckFocus(dialog, opener) {
    assert.ok(dialog.contains(document.activeElement), "focus enters the opened dialog");
    sendKey(document.activeElement, "Escape");
    for (let attempt = 0; dialog.isConnected && attempt < 50; attempt++) {
      await new Promise((resolve) => setTimeout(resolve, 20));
    }
    assert.equal(dialog.isConnected, false);
    assert.equal(document.activeElement, opener);
  }

  function sendKey(target, key) {
    for (const type of ["keydown", "keyup"]) {
      target.dispatchEvent(
        new window.KeyboardEvent(type, { bubbles: true, cancelable: true, key, code: key })
      );
    }
  }

  try {
    await import(entry);
    const route = routes.find((route) => route.path === path);
    await waitFor(route.selector, route.text);
    if (buddy) {
      await waitFor(".buddy-group-header", friend.groupLabel);
      await waitFor(".group-dm-row", group.name);
      await waitFor(".pending-message", "Co-create Dev Probe Co-creation");
      (await waitFor('[aria-label="Add Friend"]')).click();
      await waitFor('[role="dialog"]', "Add Friend");
      (await waitFor('[aria-label="Close dialog"]')).click();
      (await waitFor(".buddy-tab", "Communities")).click();
      await waitFor(".window-main", community.name);
      (await waitFor(".buddy-tab", "Friends")).click();
      await waitFor('.buddy-item[tabindex="0"], .buddy-group-header[tabindex="0"]');
      assert.equal(document.documentElement.dataset.skinOpening, "");
      initialSkin.resolve({
        ...skin,
        shells: [
          {
            window: "main",
            images: [],
            reflow: {
              nodes: [
                { id: "views", section: "content", show: "mount" },
                ...["friends", "servers", "files"].map((id) => ({
                  id,
                  section: "content",
                  show: "mount",
                })),
              ],
            },
            menus: {
              menus: [
                {
                  menu: "file",
                  items: [{ label: "Pack File Item", run: { kind: "openSettings" } }],
                },
                {
                  menu: "help",
                  items: [{ label: "Pack Help Item", run: { kind: "openSettings" } }],
                },
                {
                  menu: "tool",
                  items: [{ label: "Keyboard Shortcuts", run: { kind: "openSettings" } }],
                },
              ],
            },
            root: [
              {
                id: "menu-tool",
                role: { kind: "menuTitle" },
                label: { text: "Tools" },
                menuNames: { tool: "Tools" },
                triggers: [{ on: { kind: "leftDown" }, run: { kind: "menu", arg: "tool" } }],
              },
              {
                id: "menu-bar",
                role: { kind: "menuBar" },
                children: ["file", "help"].map((menu) => ({
                  id: `menu-${menu}`,
                  role: { kind: "menuTitle" },
                  label: { text: menu },
                  menuNames: { [menu]: `Pack ${menu} menu` },
                  triggers: [{ on: { kind: "leftDown" }, run: { kind: "menu", arg: menu } }],
                })),
              },
              {
                id: "context-trigger",
                role: { kind: "decor" },
                label: { text: "Context target" },
                menuNames: { tool: "Pack context menu" },
                triggers: [
                  { on: { kind: "rightClick" }, run: { kind: "contextMenu", arg: "tool" } },
                ],
              },
              {
                id: "views",
                role: { kind: "views" },
                children: ["friends", "servers", "files"].map((key) => ({
                  id: key,
                  role: { kind: "view", key },
                  label: { text: key === "friends" ? "Friends" : key },
                })),
              },
              ...["servers", "files"].map((view) => ({
                id: `show-${view}`,
                role: { kind: "button" },
                triggers: [{ on: { kind: "click" }, run: { kind: "showView", arg: view } }],
              })),
              {
                id: "search-servers",
                role: { kind: "button" },
                triggers: [{ on: { kind: "click" }, run: { kind: "searchFor" } }],
              },
              {
                id: "search-files",
                role: { kind: "button" },
                triggers: [{ on: { kind: "click" }, run: { kind: "downloadInfo" } }],
              },
            ],
          },
        ],
      });
      await waitFor(".skin-tree .buddy-item", friend.displayName);
      await waitFor(".skin-node-label-text", "Friends");
      await waitFor(".skin-tree .pending-message", "Co-create Dev Probe Co-creation");
      for (const [id, title] of [
        ["menu-file", "file"],
        ["menu-help", "help"],
        ["menu-tool", "Tools"],
      ]) {
        const label = await waitFor(
          `[data-skin-node="${id}"] > .skin-node-label .skin-node-label-text`
        );
        assert.equal(label.textContent, title);
      }
      const menuTrigger = await waitFor('[role="menubar"] [aria-label="Pack file menu"]');
      menuTrigger.dispatchEvent(
        new window.MouseEvent("pointerdown", { bubbles: true, cancelable: true, button: 0 })
      );
      const menuItem = await waitFor('.menu-dropdown [role="menuitem"]', "Pack File Item");
      sendKey(menuItem, "Escape");
      const tools = await waitFor('[data-skin-node="menu-tool"]');
      tools.dispatchEvent(
        new window.PointerEvent("pointerdown", {
          bubbles: true,
          cancelable: true,
          button: 0,
          pointerType: "mouse",
        })
      );
      await new Promise(setImmediate);
      assert.equal(tools.getAttribute("aria-expanded"), "true", tools.outerHTML);
      const shortcuts = await waitFor(".menu-dropdown-item", "Keyboard Shortcuts");
      shortcuts.focus();
      paint = false;
      sendKey(shortcuts, "Enter");
      await closeAndCheckFocus(await waitFor('[role="dialog"]', "Keyboard shortcuts"), tools);
      paint = true;
      (await waitFor("[data-skin-node='context-trigger']")).dispatchEvent(
        new window.MouseEvent("contextmenu", { bubbles: true, cancelable: true, button: 2 })
      );
      await waitFor(
        '[role="menu"][aria-label="Pack context menu"] [role="menuitem"]',
        "Keyboard Shortcuts"
      );
      for (const view of ["servers", "files"]) {
        (await waitFor(`[data-skin-node='show-${view}']`)).click();
        await waitFor(`[data-skin-node='${view}']:not([hidden])`);
        (await waitFor(`[data-skin-node='search-${view}']`)).click();
        await waitFor(`.local-search-input[aria-label='Search ${view}']`);
        (await waitFor('[aria-label="Close dialog"]')).click();
      }
      native.setLayout("reflowed");
      await waitFor(
        '.skin-reflow [data-skin-role="views"] > [data-skin-role="view:files"]:not([hidden])'
      );
      assert.equal(document.querySelector(".app-frame").hasAttribute("data-skin-window"), false);
      native.setLayout("authored");
      await waitFor('.app-frame[data-skin-window="main"] > .skin-tree');
    }
    if (directChat) {
      initialSkin.resolve({
        ...skin,
        shells: [
          {
            window: "chat",
            images: [],
            menus: { menus: [] },
            root: [{ id: "composer", role: { kind: "slot", key: "chatEdit" } }],
          },
        ],
      });
      const composer = await waitFor("[data-skin-node='composer'] .skin-slot-mount textarea");
      composer.value = "Keep my draft";
      composer.dispatchEvent(new window.Event("input", { bubbles: true }));
      await waitFor("[data-message-id='before-timer']", beforeTimer.body);
      const timed = {
        ...beforeTimer,
        id: 3,
        messageId: "timed-message",
        body: "A timed message",
        timestamp: beforeTimer.timestamp + 2,
        expireSeconds: 300,
        sendState: "queued",
      };
      const dmEvent = (event) => native.emit("chat-event", { channelMessage: event });
      dmEvent({
        disappearingTimerChanged: {
          context: { dm: { peerKey } },
          seconds: 300,
          setBy: ownKey,
          clientId: "timer-change",
          timestamp: beforeTimer.timestamp + 1,
        },
      });
      await waitFor(".dm-timer-notice");
      await waitFor("[data-message-id='before-timer']", beforeTimer.body);
      dmEvent({ directMessageSent: { conversationId: peerKey, message: timed } });
      await waitFor("[data-message-id='timed-message']", timed.body);
      dmEvent({
        dmSendStatus: {
          conversationId: peerKey,
          clientId: timed.messageId,
          state: "delivered",
          retry: null,
        },
      });
      await waitFor("[data-message-id='timed-message'] .message-status-delivered");
      const notice = {
        ...beforeTimer,
        id: 2,
        messageId: "timer-change",
        body: "",
        timestamp: beforeTimer.timestamp + 1,
        expireSeconds: 300,
        timerNoticeSeconds: 300,
      };
      const reply = {
        ...beforeTimer,
        id: 4,
        messageId: "reply",
        senderId: peerKey,
        body: "A reply",
        timestamp: beforeTimer.timestamp + 3,
        isOwn: false,
        expireSeconds: 300,
        expireAt: Date.now() + 300_000,
      };
      const priorReads = native.historyReads();
      native.setHistory([beforeTimer, notice, { ...timed, sendState: "delivered" }, reply]);
      dmEvent({
        directMessageReceived: {
          conversationId: peerKey,
          peerKey,
          body: reply.body,
          timestamp: reply.timestamp,
          isOwn: false,
          serverMessageId: reply.messageId,
        },
      });
      // When history is re-read, the peer's live row gains its stored expiry.
      await waitFor("[data-message-id='reply'] .message-expiry");
      assert.ok(native.historyReads() > priorReads);
      await waitFor("[data-message-id='before-timer']", beforeTimer.body);
      await waitFor("[data-message-id='timed-message'] .message-status-delivered");

      window.dispatchEvent(new window.KeyboardEvent("keydown", { key: "f", ctrlKey: true }));
      // The first chord can arrive before the Host has recorded the peer.
      await new Promise(setImmediate);
      native.acknowledgeFriendSelection();
      const search = await waitFor(".local-search-input");
      search.value = "matching text";
      search.dispatchEvent(new window.Event("input", { bubbles: true }));
      await waitFor(".local-search-hit", search.value);
      (await waitFor('[aria-label="Close dialog"]')).click();

      const nextHref = "skin://localhost/other-test/tokens.css";
      native.switchSkin({
        ...skin,
        id: "builtin:other-test",
        tokensHref: nextHref,
        shells: [
          {
            window: "chat",
            images: [],
            menus: { menus: [] },
            root: [{ id: "new-composer", role: { kind: "slot", key: "chatEdit" } }],
          },
        ],
      });
      const moved = await waitFor("[data-skin-node='new-composer'] .skin-slot-mount textarea");
      assert.equal(moved, composer);
      assert.equal(moved.value, "Keep my draft");
      assert.equal(document.getElementById("rekindle-skin")?.getAttribute("href"), nextHref);
    }
    if (groupChat) {
      await waitFor(".skin-tree");
      for (const [id, , capability] of callCaps) {
        native.emit("skin-signals-event", {
          system: {
            skinSignals: {
              window: "chat",
              set: {
                focused: true,
                can: [capability],
                cannot: callCaps.map(([, , cap]) => cap).filter((cap) => cap !== capability),
                userTyping: false,
                voiceRinging: id === "join",
                talking: false,
                disconnected: false,
                newNotification: false,
                disabledReasons: {},
              },
            },
          },
        });
        await waitFor(
          `.skin-tree[data-skin-signals="live"] [data-skin-node='${id}']:not([hidden])`
        );
        assert.deepEqual(
          [...document.querySelectorAll(".skin-tree [data-skin-role='decor']:not([hidden])")].map(
            (node) => node.dataset.skinNode
          ),
          [id]
        );
      }
    }
    if (path.startsWith("/community?")) {
      await waitFor(".member-item", member.displayName);
      (await waitFor('[aria-label="Search community"]')).click();
      await waitFor('[role="dialog"]', "Search messages");
      (await waitFor('[aria-label="Close search panel"]')).click();
      await waitFor(".community-main textarea");
      native.emit("community-event", {
        channelMessage: {
          new: {
            community: communityId,
            channel: channelId,
            messageId: "live-post",
            senderPseudonym: peerKey,
            sequence: 1,
            timestamp: Date.now(),
            body: "A live community post",
            replyToMessageId: null,
            forwardedFromAuthor: null,
            forwardedFromName: null,
            automodBlurred: false,
          },
        },
      });
      await waitFor("[data-message-id='live-post']", "A live community post");
      native.emit("community-event", {
        membership: {
          joinWithdrawn: { community: communityId, reasonText: "The inviter withdrew this join" },
        },
      });
      await waitFor(".removal-banner", "The inviter withdrew this join");
    }
    if (path.startsWith("/community?")) {
      const rail = await waitFor(".community-layout > .right-panel .member-list");
      const self = await waitFor(`[data-pseudonym="${ownKey}"]`);
      assert.ok(rail.contains(self));
      self.click();
      const edit = await waitFor(".profile-popup-action-btn", "Edit profile");
      paint = false;
      edit.click();
      await closeAndCheckFocus(await waitFor('[role="dialog"]', "Edit community profile"), self);

      const peer = await waitFor(`[data-pseudonym="${peerKey}"]`);
      peer.dispatchEvent(
        new window.MouseEvent("contextmenu", { bubbles: true, cancelable: true, button: 2 })
      );
      const manage = await waitFor(".community-member-menu [role=menuitem]", "Manage Roles");
      sendKey(manage, "Enter");
      const roles = await waitFor('[role="dialog"]', "Roles for");
      assert.ok(roles.querySelector('input[type="search"]'));
      await closeAndCheckFocus(roles, peer);
      paint = true;
      native.setLayout("reflowed");
      const compact = await waitFor(".skin-reflow .community-layout");
      assert.ok(compact.querySelector(":scope > .community-sidebar"));
      assert.ok(compact.querySelector(":scope > .community-main"));
      assert.ok(compact.querySelector(":scope > .right-panel")?.contains(rail));
      native.setLayout("authored");
      await waitFor(".skin-tree .community-layout");
    }
    if (path === "/settings") {
      assert.deepEqual(
        [...document.querySelectorAll(".form-tabs [role=tab]")].map((tab) => tab.id),
        Object.keys(settings).map((id) => `settings-tab-${id}`)
      );
      for (const [tab, title] of Object.entries(settings)) {
        document.getElementById(`settings-tab-${tab}`).click();
        await waitFor(`[aria-labelledby="settings-tab-${tab}"]`, title);
        await waitFor(`#settings-tab-${tab}[tabindex="0"]`);
        if (tab === "appearance") {
          const radio = await waitFor('.skin-list input[type="radio"]');
          assert.equal(radio.checked, true);
        }
      }
    }
    await waitFor("#rekindle-skin");
    const result = await finished.promise;
    assert.equal(result.href, href);
    if (buddy || directChat) {
      assert.equal(result.treeMounted, true);
      assert.equal(result.openingCleared, true);
    }
    checkDiagnostics();
    assert.deepEqual([...unexpected], [], "Native calls without fixtures");
  } finally {
    window.close();
  }
}
