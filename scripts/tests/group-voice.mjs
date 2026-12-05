import assert from "node:assert/strict";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import solid from "@solidjs/vite-plugin";
import { JSDOM } from "jsdom";
import { build } from "vite";

const entry = fileURLToPath(new URL("./fixtures/group-voice.mjs", import.meta.url));
const callPages = [
  ["ChatButtonCall", "hostVoiceChat"],
  ["ChatButtonAnswerCall", "voiceChat"],
  ["ChatButtonCancelCall", "cancelVoiceChat"],
  ["ChatButtonLeaveCall", "leaveVoiceChat"],
];
const groupId = "11".repeat(16);

// Symbiosis's TabbedCall switches among these four pages on Host signals.
const shell = {
  window: "chat",
  menus: { menus: [] },
  root: [{
    id: "TabbedCall",
    role: { kind: "decor" },
    controlGroup: 2,
    children: callPages.map(([id]) => ({ id, role: { kind: "button" } })),
    triggers: [
      ["can", "hostVoiceChat", 0],
      ["cannot", "voiceChat", 0],
      ["can", "voiceChat", 1],
      ["can", "cancelVoiceChat", 2],
      ["can", "leaveVoiceChat", 3],
    ].map(([kind, arg, page]) => ({
      on: { kind: "app", arg: { kind, arg } },
      run: { kind: "groupPage", arg: { group: 2, page } },
    })),
  }],
};

test("both group chat windows return to Call when the Host cancels the ring", async (t) => {
  const [{ output }] = await build({
    configFile: false,
    logLevel: "silent",
    plugins: [solid({ dev: true, refresh: false })],
    resolve: { alias: { "@": fileURLToPath(new URL("../../src", import.meta.url)) } },
    build: {
      write: false,
      minify: false,
      lib: { entry, name: "groupVoiceTest", formats: ["iife"] },
    },
  });

  async function open(label) {
    const { window } = new JSDOM("", {
      runScripts: "outside-only",
      url: `http://localhost/chat?group=${groupId}`,
    });
    t.after(() => window.close());
    const callbacks = new Map();
    let callbackId;
    let index = 0;
    window.__TAURI_INTERNALS__ = {
      transformCallback(callback) {
        const id = callbacks.size;
        callbacks.set(id, callback);
        return id;
      },
      async invoke(command, { channel }) {
        assert.equal(command, "subscribe_events");
        callbackId = Number(channel.toJSON().replace("__CHANNEL__:", ""));
      },
    };
    window.eval(output[0].code);
    const app = window.groupVoiceTest;
    await app.subscribe();
    return {
      mount: () => app.mount(window.JSON.parse(JSON.stringify(shell))),
      signal(capability, seq) {
        const can = [capability];
        const cannot = callPages.map(([, cap]) => cap).filter((cap) => cap !== capability);
        callbacks.get(callbackId)({
          index: index++,
          message: {
            cursor: { epoch: 1, seq },
            channel: "skin-signals-event",
            payload: {
              system: {
                skinSignals: {
                  window: label,
                  set: { can, cannot, disabledReasons: {} },
                },
              },
            },
          },
        });
        app.flush();
      },
      shown() {
        return callPages
          .map(([id]) => id)
          .filter((id) => !window.document.querySelector(`[data-skin-node="${id}"]`).hidden);
      },
    };
  }

  const first = await open(`chat-g${groupId}`);
  const second = await open(`chat-g${groupId}-second`);
  first.mount();
  const detach = second.mount();
  for (const webview of [first, second]) {
    webview.signal("hostVoiceChat", 1);
    assert.deepEqual(webview.shown(), ["ChatButtonCall"]);
    webview.signal("voiceChat", 2);
    assert.deepEqual(webview.shown(), ["ChatButtonAnswerCall"]);
  }

  // The second webview keeps its stream while its skin root is replaced.
  // The cancellation reaches its signal store before the new root mounts.
  detach();
  first.signal("hostVoiceChat", 3);
  second.signal("hostVoiceChat", 3);
  second.mount();
  assert.deepEqual(first.shown(), ["ChatButtonCall"]);
  assert.deepEqual(second.shown(), ["ChatButtonCall"]);
});
