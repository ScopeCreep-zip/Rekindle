import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";
import { JSDOM } from "jsdom";
import { build } from "vite";

const href = "skin://localhost/test/tokens.css";
const image = "skin://localhost/test/frame.png";
const node = ".skin-tree [data-skin-node='plate']";
const key = {
  skinContentKey: href,
  surfaceIncarnation: "1",
  documentEpoch: "1",
  geometryRevision: "1",
  scale: 1,
};
const snapshot = { key, mode: "authored", viewport: [0, 0] };
const skin = {
  id: "builtin:test",
  base: "dark",
  tokensHref: href,
  images: [],
  frameImages: { main: [image] },
  shells: [
    {
      window: "main",
      images: [],
      menus: { menus: [] },
      root: [{ id: "plate", role: { kind: "decor" } }],
    },
  ],
};
const nextTurn = () => new Promise(setImmediate);
const switchedHref = "skin://localhost/switched/tokens.css";

test("a served buddy skin stages its sheet and finishes after its tree mounts", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "rekindle-skin-test-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const entry = fileURLToPath(new URL("./fixtures/skin-apply.tsx", import.meta.url));
  // Compile the real skin hook and renderer using the application's browser compiler.
  const bundle = await build({
    logLevel: "silent",
    build: { write: false, minify: false, lib: { entry, formats: ["es"] } },
  });
  const chunk = bundle[0].output.find((file) => file.type === "chunk" && file.isEntry);
  const script = join(dir, "skin-apply.mjs");
  await writeFile(script, chunk.code);

  const { window } = new JSDOM("<main></main>", { url: "https://tauri.localhost/buddy-list" });
  t.after(() => window.close());
  const { document } = window;
  const finishes = [];
  const layout = Promise.withResolvers();
  const decoded = Promise.withResolvers();
  const imageRequests = [];
  Object.assign(globalThis, {
    window,
    document,
    AbortController: window.AbortController,
    MutationObserver: window.MutationObserver,
    ResizeObserver: class {
      observe() {}
      disconnect() {}
    },
    Image: class {
      decode() {
        imageRequests.push(this.src);
        return decoded.promise;
      }
      removeAttribute() {}
    },
  });
  const callbacks = new Map();
  let callbackId = 0;
  let push;
  let currentLayout = layout.promise;
  let currentHref = href;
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
        case "wait_skin_open":
          return new Promise(() => {});
        case "skin_layout":
          return currentLayout;
        case "subscribe_events":
          push = callbacks.get(args.channel.id);
          return;
        case "get_skin":
          return { value: skin, undo: null };
        case "start_skin_apply":
          assert.equal(args.href, currentHref);
          return "attempt-1";
        case "finish_skin_apply":
          finishes.push({ ...args, treeMounted: document.querySelector(node) !== null });
          return;
        case "get_identity":
          return { value: null, undo: null };
        case "get_friends":
        case "get_community_details":
          return { value: [], undo: null };
        default:
          assert.fail(`Unexpected native call ${command}`);
      }
    },
  };
  const { mount } = await import(pathToFileURL(script));
  const { dispose, skinSheetLinked, hydrateState, friendsState, communityState } = mount(
    document.querySelector("main")
  );
  try {
    await nextTurn();
    assert.deepEqual(imageRequests, [image]);
    assert.equal(document.querySelector("link"), null);
    decoded.resolve();
    await nextTurn();
    const staged = document.querySelector('link[media="not all"]');
    assert.equal(staged?.getAttribute("href"), href);
    staged.dispatchEvent(new window.Event("load"));
    await nextTurn();
    assert.equal(document.querySelector('link[media="not all"]'), staged);
    assert.deepEqual(finishes, []);

    layout.resolve(snapshot);
    await nextTurn();
    assert.equal(skinSheetLinked(), 1);
    assert.equal(document.getElementById("rekindle-skin"), staged);
    assert.deepEqual(finishes, [{ attemptId: "attempt-1", href, treeMounted: true }]);
    assert.equal(document.documentElement.dataset.skinOpening, undefined);

    await t.test("a skin change reads the layout if its push was missed", async () => {
      currentHref = switchedHref;
      currentLayout = {
        ...snapshot,
        key: { ...key, skinContentKey: switchedHref, geometryRevision: "2" },
      };
      assert.ok(push);
      // Native has a matching allocation even though this webview received
      // the skin event without the corresponding layout event.
      push({
        index: 0,
        message: {
          channel: "skin-event",
          cursor: null,
          payload: {
            system: { skinChanged: { skin: { ...skin, tokensHref: switchedHref } } },
          },
        },
      });
      await nextTurn();
      const switched = document.querySelector('link[media="not all"]');
      assert.equal(switched?.getAttribute("href"), switchedHref);
      switched.dispatchEvent(new window.Event("load"));
      await nextTurn();
      assert.equal(document.getElementById("rekindle-skin"), switched);
      assert.equal(finishes.at(-1)?.href, switchedHref);
    });

    await t.test(
      "the first empty snapshots preserve the buddy window's reactive maps",
      async () => {
        await hydrateState();
        assert.deepEqual(Object.keys(friendsState.friends), []);
        assert.deepEqual(Object.keys(communityState.opPublications), []);
      }
    );
  } finally {
    dispose();
  }
});
