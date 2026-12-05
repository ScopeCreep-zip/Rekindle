import assert from "node:assert/strict";
import { formatWithOptions } from "node:util";
import { JSDOM } from "jsdom";
import { StrictSelectorError } from "webdriverio";
import { press } from "../../../e2e/walk/helpers.ts";
import { menu, selectSettingsTab } from "../../../e2e/walk/nav.ts";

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
  groupDmBlock: null,
};
const secondFriend = { ...friend, publicKey: "66".repeat(32), displayName: "Second Peer" };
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
  moderation: {},
};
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

const createdGroup = { ...group, groupId: "77".repeat(16), name: "Created Room" };
const review = (kind) => ({
  intentId: kind,
  kind,
  class: "consequential",
  subject: { named: { name: createdGroup.name } },
  facts: [],
  escalations: [],
  reversibility: "needsOthers",
  notifies: "nobody",
  proof: "commit",
  expiresAtMs: Date.now() + 60_000,
  acknowledgement: null,
  cancelSends: false,
});
const hostLobby = {
  lobbyId: "88".repeat(16),
  hostKey: ownKey,
  gameId: 4181,
  members: [],
  state: { kind: "open" },
  join: { allowed: false, reason: "ownLobby" },
  leave: { allowed: false, reason: "ownLobby" },
  launch: { allowed: false, reason: "noMembers" },
  close: { allowed: true },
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
    { id: "chat-area", role: { kind: "slot", key: "chatArea" } },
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

const skinCredits = { authors: [], contributors: [], url: null, licence: "noneStated" };
const skinChoices = ["Dev Probe Skin", "Second Dev Probe Skin"].map((name, index) => ({
  id: index === 0 ? skin.id : "builtin:test-alternate",
  name,
  importedAt: null,
  credits: null,
  shortTargets: 0,
  conforming: true,
}));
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
  get_friends: [friend, secondFriend],
  group_dm_messages: [],
  get_community_details: [community],
  get_community_members: [member],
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
    skins: skinChoices,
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
  get_game_name: "Dev Probe Game",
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
  let groups = [group];
  const openedGroups = [];
  const lobbyGet = Promise.withResolvers();
  const commitReply = Promise.withResolvers();
  const openedSettings = [];
  const openedProfiles = [];
  let skinHref = href;
  let layoutRevision = 1;
  const friendSelection = Promise.withResolvers();
  let friendSelected = false;
  const ok = (value) => ({ value, undo: null });
  const openSearch = (scope) => ok({ kind: "shell", arg: { kind: "openSearch", arg: { scope } } });
  function runSkinAction(args) {
    if (args.action.kind === "logOff") {
      throw { type: "intentRequired", data: review("logout") };
    }
    if (args.action.kind === "newGroup") {
      return ok({ kind: "shell", arg: { kind: "openPanel", arg: "newGroup" } });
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
      if (command === "group_dm_list") return ok(groups);
      if (command === "lobby_get" && path.startsWith("/chat?group"))
        return ok(await lobbyGet.promise);
      if (Object.hasOwn(hostReplies, command)) return { value: hostReplies[command], undo: null };
      if (Object.hasOwn(directReplies, command)) return directReplies[command];
      switch (command) {
        case "group_dm_create":
          assert.equal(args.name, createdGroup.name);
          assert.deepEqual(args.members, [peerKey, secondFriend.publicKey]);
          throw { type: "intentRequired", data: review("createGroupDm") };
        case "open_chat_window":
          openedGroups.push(args.target.group);
          return;
        case "intent_commit":
          assert.equal(args.proof, "commit");
          if (args.intentId === "createGroupDm") {
            groups = [...groups, createdGroup];
            return ok({ status: "ok" });
          }
          if (args.intentId === "logout") return ok({ state: "locked" });
          assert.equal(args.intentId, "reEnrolDevice");
          return ok(await commitReply.promise);
        case "lobby_host":
          assert.equal(args.groupId, groupId);
          emit("chat-event", { groupDm: { lobby: { groupId, lobby: hostLobby } } });
          return ok({ status: "ok" });
        case "open_profile_window":
          openedProfiles.push({
            key: args.publicKey,
            contextMenuMounted: window.document.querySelector(".context-menu") !== null,
          });
          return;
        case "open_settings_window":
          openedSettings.push(args.tab);
          return;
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
          return {
            mode: "authored",
            viewport: [0, 0],
            key: {
              skinContentKey: skinHref,
              surfaceIncarnation: "1",
              documentEpoch: "1",
              geometryRevision: String(layoutRevision),
              scale: 1,
            },
          };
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
    openedSettings,
    openedProfiles,
    openedGroups,
    finishLobbyGet: lobbyGet.resolve,
    finishCommit: commitReply.resolve,
    acknowledgeFriendSelection: friendSelection.resolve,
    setHistory(rows) {
      history = rows;
    },
    switchSkin(next) {
      skinHref = next.tokensHref;
      layoutRevision++;
      emit("skin-event", { system: { skinChanged: { skin: next } } });
      emit("skin-layout-event", {
        mode: "authored",
        viewport: [0, 0],
        key: {
          skinContentKey: skinHref,
          surfaceIncarnation: "1",
          documentEpoch: "1",
          geometryRevision: String(layoutRevision),
          scale: 1,
        },
      });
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
    "PointerEvent",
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
    reportError: (error) =>
      window.dispatchEvent(new window.ErrorEvent("error", { error, message: error.message })),
    getComputedStyle: window.getComputedStyle.bind(window),
    requestAnimationFrame: window.requestAnimationFrame.bind(window),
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
  if (!buddy && !directChat) {
    initialSkin.resolve(groupChat ? { ...skin, shells: [groupShell] } : skin);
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

  function elements(selector) {
    return [...document.querySelectorAll(selector)].map((element) => ({
      element,
      click: async () => element.click(),
      getAttribute: async (name) => element.getAttribute(name),
      getText: async () => element.textContent,
      isDisplayed: async () => element.isConnected && !element.closest("[hidden]"),
    }));
  }

  // The walk runs against the real DOM. Model only the driver's element
  // operations and WebdriverIO 10's strict single-result selector.
  const driver = {
    $: async (selector) => {
      const matches = elements(selector);
      if (matches.length > 1) throw new StrictSelectorError(selector, matches.length);
      return matches[0] ?? { isDisplayed: async () => false };
    },
    $$: async (selector) => elements(selector),
    execute: async (fn, target) => {
      const result = target ? fn(target.element) : fn();
      // Let Solid settle between separate page-side commands.
      await new Promise(setImmediate);
      return result;
    },
  };
  document.getAnimations = () => [];

  async function waitUntilRemoved(selector) {
    for (let attempt = 0; attempt < 100; attempt++) {
      if (document.querySelector(selector) === null) return;
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    assert.fail(`Still mounted: ${selector}`);
  }

  /** Run `step`, then require the document to settle: a bounded number of
   *  DOM mutations in the next 300 ms, not a self-sustaining loop. */
  async function quietAfter(step) {
    await step();
    let records = 0;
    const observer = new window.MutationObserver((list) => {
      records += list.length;
    });
    observer.observe(document, {
      subtree: true,
      childList: true,
      attributes: true,
      characterData: true,
    });
    await new Promise((resolve) => setTimeout(resolve, 300));
    observer.disconnect();
    assert.ok(records < 50, `${records} DOM mutations in 300 ms after the step settled`);
  }

  async function exerciseMenu(trigger, label) {
    await press({ execute: (fn, element) => fn(element) }, trigger);
    const item = await waitFor('.menu-dropdown [role="menuitem"]', label);
    assert.equal(trigger.getAttribute("aria-expanded"), "true");
    item.dispatchEvent(
      new window.KeyboardEvent("keydown", { bubbles: true, cancelable: true, key: "Escape" })
    );
    await waitFor(`#${trigger.id}[aria-expanded="false"]`);
  }

  try {
    await import(entry);
    const route = routes.find((route) => route.path === path);
    await waitFor(route.selector, route.text);
    if (buddy) {
      native.emit("presence-event", {
        presence: {
          friendChanged: {
            peerKey,
            snapshot: {
              status: null,
              statusMessage: null,
              idle: null,
              game: {
                playing: {
                  gameName: "Dev Probe Game",
                  gameId: 4181,
                  elapsedSeconds: 5,
                  serverAddress: null,
                  iconKey: null,
                  joinable: false,
                  joinableReason: "noServer",
                },
              },
            },
          },
        },
      });
      await waitFor(".buddy-item", "Dev Probe Game");
      await waitFor(".buddy-group-header", friend.groupLabel);
      await waitFor(".group-dm-row", group.name);
      await waitFor(".pending-message", "Co-create Dev Probe Co-creation");
      await exerciseMenu(await waitFor(".menu-bar-item", "Rekindle"), "Profile");
      const rekindle = elements(".menu-bar-item").find(({ element }) =>
        element.textContent.includes("Rekindle")
      );
      await press(driver, rekindle);
      await waitFor('.menu-dropdown [role="menuitem"]', "Profile");
      await menu(driver, "Rekindle", "Profile");
      assert.deepEqual(native.openedSettings, ["profile"]);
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
            menus: {
              menus: [
                {
                  menu: "file",
                  items: [
                    { label: "Pack File Item", run: { kind: "openSettings" } },
                    { label: "New Group…", run: { kind: "newGroup" } },
                    { label: "Log Off", run: { kind: "logOff" } },
                  ],
                },
                {
                  menu: "help",
                  items: [{ label: "Pack Help Item", run: { kind: "openSettings" } }],
                },
                {
                  menu: "tool",
                  items: [{ label: "Pack Context Item", run: { kind: "openSettings" } }],
                },
              ],
            },
            root: [
              {
                id: "menu-bar",
                role: { kind: "menuBar" },
                children: [
                  {
                    id: "XfireMenu",
                    role: { kind: "menuTitle" },
                    label: { text: "file" },
                    menuNames: { file: "Pack file menu" },
                    triggers: [{ on: { kind: "leftDown" }, run: { kind: "menu", arg: "file" } }],
                  },
                ],
              },
              {
                id: "menu-help",
                role: { kind: "menuTitle" },
                label: { text: "help" },
                menuNames: { help: "Pack help menu" },
                triggers: [{ on: { kind: "leftDown" }, run: { kind: "menu", arg: "help" } }],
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
      await exerciseMenu(
        await waitFor('[role="menubar"] [aria-label="Pack file menu"]'),
        "Pack File Item"
      );
      const friendRow = await waitFor(".skin-tree .buddy-item", friend.displayName);
      friendRow.dispatchEvent(
        new window.MouseEvent("contextmenu", { bubbles: true, cancelable: true, button: 2 })
      );
      const viewProfile = await waitFor(".context-menu-item", "View Profile");
      await press({ execute: (fn, element) => fn(element) }, viewProfile);
      for (let attempt = 0; attempt < 250 && native.openedProfiles.length === 0; attempt++) {
        await new Promise((resolve) => setTimeout(resolve, 10));
      }
      assert.deepEqual(native.openedProfiles, [{ key: peerKey, contextMenuMounted: false }]);
      await menu(driver, "Rekindle", "New Group…");
      const name = await waitFor("#new-group-name");
      name.value = createdGroup.name;
      name.dispatchEvent(new window.Event("input", { bubbles: true }));
      const peers = [...document.querySelectorAll(".group-dm-picker input")];
      assert.equal(peers.length, 2);
      for (const peer of peers) peer.click();
      await new Promise(setImmediate);
      (await waitFor(".group-dm-picker ~ .modal-footer [type=submit]:enabled")).click();
      (await waitFor(".intent-dialog .sec-btn-commit")).click();
      await waitUntilRemoved("#new-group-name");
      await waitUntilRemoved(".intent-dialog");
      const row = await waitFor(".group-dm-row", createdGroup.name);
      row.dispatchEvent(new window.MouseEvent("dblclick", { bubbles: true }));
      await new Promise(setImmediate);
      assert.deepEqual(native.openedGroups, [createdGroup.groupId]);
      // The pack menu opens and closes over the new group with no
      // unbounded reactive work (Linux layout-friends: a busy loop here).
      const packMenu = await waitFor('[data-skin-node="XfireMenu"]');
      await quietAfter(() => exerciseMenu(packMenu, "New Group…"));

      // The Host can clear a backend hold while its commit reply is pending.
      const held = { review: review("reEnrolDevice"), holdId: "held-review" };
      native.emit("intent-event", { intentPending: held });
      (await waitFor(".intent-dialog .sec-btn-commit")).click();
      await waitFor(".intent-dialog .sec-btn-commit:disabled");
      native.emit("intent-event", { heldReviews: [] });
      await waitUntilRemoved(".intent-dialog");
      native.finishCommit({ status: "ok" });
      await menu(driver, "Rekindle", "Log Off");
      const logOff = await waitFor(".intent-dialog .sec-btn-commit", "Logout");
      logOff.click();
      logOff.focus();
      await waitUntilRemoved(".intent-dialog");
      await exerciseMenu(await waitFor('[aria-label="Pack help menu"]'), "Pack Help Item");
      (await waitFor("[data-skin-node='context-trigger']")).dispatchEvent(
        new window.MouseEvent("contextmenu", { bubbles: true, cancelable: true, button: 2 })
      );
      await waitFor(
        '[role="menu"][aria-label="Pack context menu"] [role="menuitem"]',
        "Pack Context Item"
      );
      for (const view of ["servers", "files"]) {
        (await waitFor(`[data-skin-node='show-${view}']`)).click();
        await waitFor(`[data-skin-node='${view}']:not([hidden])`);
        (await waitFor(`[data-skin-node='search-${view}']`)).click();
        await waitFor(`.local-search-input[aria-label='Search ${view}']`);
        (await waitFor('[aria-label="Close dialog"]')).click();
      }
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
      (await waitFor(".game-lobby button", "Host a game lobby")).click();
      const title = await waitFor(".game-lobby-title", "Dev Probe Game");
      assert.match(title.textContent, /hosted by You/);
      native.finishLobbyGet(null);
      await new Promise(setImmediate);
      assert.equal(document.querySelector(".game-lobby-title"), title);
      assert.equal((await waitFor(".game-lobby-member")).textContent, "You");
      native.emit("chat-event", {
        groupDm: { lobby: { groupId, lobby: { ...hostLobby, members: [peerKey], launch: { allowed: true } } } },
      });
      await waitFor(".game-lobby-member", friend.displayName);
      assert.equal((await waitFor(".game-lobby-actions button", "Launch")).getAttribute("aria-disabled"), null);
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
    if (path === "/settings") {
      assert.deepEqual(
        [...document.querySelectorAll(".form-tabs [role=tab]")].map((tab) => tab.id),
        Object.keys(settings).map((id) => `settings-tab-${id}`)
      );
      for (const [tab, title] of Object.entries(settings)) {
        if (tab === "appearance") {
          await selectSettingsTab(driver, "Appearance");
          const radios = [...document.querySelectorAll('.skin-list input[type="radio"]')];
          assert.deepEqual(
            radios.map((radio) => radio.closest("label").textContent.trim()),
            skinChoices.map((choice) => choice.name)
          );
          assert.deepEqual(
            radios.map((radio) => radio.checked),
            [true, false]
          );
        } else {
          document.getElementById(`settings-tab-${tab}`).click();
        }
        await waitFor(`[aria-labelledby="settings-tab-${tab}"]`, title);
        await waitFor(`#settings-tab-${tab}[tabindex="0"]`);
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
