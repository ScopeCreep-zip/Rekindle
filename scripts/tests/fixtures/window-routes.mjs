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
  list_skins: { skins: [], active: skin.id, login: skin.id, trial: null },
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
  const label = path.split(/[/?]/)[1];
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label }, currentWebview: { label } },
    transformCallback: () => ++callbackId,
    unregisterCallback() {},
    async invoke(command, args) {
      if (Object.hasOwn(hostReplies, command)) return { value: hostReplies[command], undo: null };
      if (Object.hasOwn(directReplies, command)) return directReplies[command];
      switch (command) {
        case "plugin:event|listen":
          return ++callbackId;
        case "plugin:event|unlisten":
        case "subscribe_events":
          return;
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
            viewport: [800, 600],
            key: {
              skinContentKey: href,
              surfaceIncarnation: "1",
              documentEpoch: "1",
              geometryRevision: "1",
              scale: 1,
            },
          };
        default:
          unexpected.add(command);
          throw new Error(`Unexpected native call ${command}`);
      }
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
  if (!buddy && !directChat) initialSkin.resolve(skin);
  installNativeMock(window, path, unexpected, initialSkin.promise, finished.resolve);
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
    checkDiagnostics();
    assert.fail(
      `Missing ${selector} ${text ?? ""}. Native calls without fixtures: ${[...unexpected]}`
    );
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
                  items: [{ label: "Pack Context Item", run: { kind: "openSettings" } }],
                },
              ],
            },
            root: [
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
              { id: "friends", role: { kind: "view", key: "friends" }, label: { text: "Friends" } },
            ],
          },
        ],
      });
      await waitFor(".skin-tree .buddy-item", friend.displayName);
      await waitFor(".skin-node-label-text", "Friends");
      await waitFor(".skin-tree .pending-message", "Co-create Dev Probe Co-creation");
      const menuTrigger = await waitFor('[role="menubar"] [aria-label="Pack file menu"]');
      menuTrigger.dispatchEvent(
        new window.MouseEvent("pointerdown", { bubbles: true, cancelable: true, button: 0 })
      );
      const menuItem = await waitFor('.menu-dropdown [role="menuitem"]', "Pack File Item");
      menuItem.dispatchEvent(
        new window.KeyboardEvent("keydown", { bubbles: true, cancelable: true, key: "Escape" })
      );
      (await waitFor("[data-skin-node='context-trigger']")).dispatchEvent(
        new window.MouseEvent("contextmenu", { bubbles: true, cancelable: true, button: 2 })
      );
      await waitFor(
        '[role="menu"][aria-label="Pack context menu"] [role="menuitem"]',
        "Pack Context Item"
      );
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
      await waitFor("[data-skin-node='composer'] .skin-slot-mount textarea");
    }
    if (path.startsWith("/community?")) {
      await waitFor(".member-item", member.displayName);
      (await waitFor('[aria-label="Search community"]')).click();
      await waitFor('[role="dialog"]', "Search messages");
      (await waitFor('[aria-label="Close search panel"]')).click();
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
