import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { JSDOM } from "jsdom";
import { build } from "vite";
import solid from "vite-plugin-solid";

const root = fileURLToPath(new URL("../../../", import.meta.url));
const entry = "virtual:group-lobby-route";
const groupId = "33".repeat(16);
const hostKey = "11".repeat(32);
export const peerKey = "22".repeat(32);
export const hostLobby = {
  lobbyId: "88".repeat(16),
  hostKey,
  gameId: 4181,
  members: [],
  state: { kind: "open" },
  join: { allowed: false, reason: "ownLobby" },
  leave: { allowed: false, reason: "ownLobby" },
  launch: { allowed: false, reason: "noMembers" },
  close: { allowed: true },
};

export async function mountLobbyRoute(t) {
  const bundle = await build({
    root,
    configFile: false,
    logLevel: "silent",
    plugins: [
      solid(),
      {
        name: "group-lobby-route",
        resolveId(id) {
          if (id === entry) return `\0${id}`;
        },
        load(id) {
          if (id !== `\0${entry}`) return;
          return `
            import { createComponent } from "solid-js";
            import { render } from "solid-js/web";
            import GameLobbyCard from "/src/components/chat/GameLobbyCard.tsx";
            import { startEventStream } from "/src/ipc/channels";
            import { setAuthState } from "/src/stores/auth.store";
            window.mountLobby = (root, props, hostKey) => {
              setAuthState("publicKey", hostKey);
              const dispose = render(() => createComponent(GameLobbyCard, props), root);
              void startEventStream();
              return dispose;
            };
          `;
        },
      },
    ],
    build: {
      write: false,
      minify: false,
      lib: { entry, name: "groupLobbyRoute", formats: ["iife"] },
      rollupOptions: { input: entry },
    },
  });
  const { window } = new JSDOM('<div id="root"></div>', {
    url: "https://tauri.localhost/chat?group",
    runScripts: "outside-only",
  });
  t.after(() => window.close());

  const callbacks = new Map();
  let callbackId = 0;
  let index = 0;
  let stream;
  let snapshotReads = 0;
  const subscribed = Promise.withResolvers();
  const live = Promise.withResolvers();
  const snapshotRequested = Promise.withResolvers();
  const snapshot = Promise.withResolvers();
  const hosted = Promise.withResolvers();
  const acknowledgement = Promise.withResolvers();
  const done = (value) => ({ value, undo: null });
  window.__TAURI_INTERNALS__ = {
    transformCallback(callback) {
      callbacks.set(++callbackId, callback);
      return callbackId;
    },
    unregisterCallback(id) {
      callbacks.delete(id);
    },
    async invoke(command, args) {
      switch (command) {
        case "subscribe_events":
          stream = callbacks.get(args.channel.id);
          subscribed.resolve();
          return live.promise;
        case "lobby_get":
          assert.equal(args.groupId, groupId);
          snapshotReads++;
          snapshotRequested.resolve();
          return done(await snapshot.promise);
        case "lobby_host":
          assert.equal(args.groupId, groupId);
          hosted.resolve();
          await acknowledgement.promise;
          return done({ status: "ok" });
        case "get_game_name":
          assert.equal(args.gameId, hostLobby.gameId);
          return "Dev Probe Game";
        default:
          assert.fail(`Unexpected native call: ${command}`);
      }
    },
  };

  window.eval(bundle[0].output.find((file) => file.isEntry).code);
  const { document } = window;
  const dispose = window.mountLobby(
    document.getElementById("root"),
    // No compact row: the card draws in place, as it does on a skin without one.
    { groupId, memberNames: { [peerKey]: "Dev Probe Friend" }, compactRow: () => undefined },
    hostKey
  );
  t.after(dispose);

  return {
    document,
    subscribed: subscribed.promise,
    markLive: live.resolve,
    snapshotRequested: snapshotRequested.promise,
    finishSnapshot: snapshot.resolve,
    snapshotReads: () => snapshotReads,
    hosted: hosted.promise,
    acknowledgeHost: acknowledgement.resolve,
    emitLobby(lobby, id = groupId) {
      const sent = index++;
      stream({
        index: sent,
        message: {
          // The node stamps every frame with its time (`rekindle_ipc::Timestamp`).
          now: { epoch: 1, monotonicMs: sent, wallMs: 1_700_000_000_000 + sent },
          channel: "chat-event",
          payload: { groupDm: { lobby: { groupId: id, lobby } } },
          cursor: null,
        },
      });
    },
  };
}
