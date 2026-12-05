// Run with node --experimental-transform-types --test scripts/tests/skin-layout.mjs.
// Exercise the window's layout follower (ADR 0024) with a controllable native side.
import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { test } from "node:test";

const module = new URL("../../src/hooks/skin_layout.ts", import.meta.url);
const native = { requests: [], reply: null, onLayout: null, resize: null };
globalThis.native = native;

const imports = {
  "solid-js": `
    export const createSignal = (value) => [() => value, (next) => {
      value = typeof next === "function" ? next(value) : next;
    }];
  `,
  "../ipc/channels": `
    export async function subscribeSkinLayout(onLayout) {
      native.onLayout = onLayout;
      return () => {};
    }
  `,
  "../ipc/commands": `
    export const commands = {
      async skinLayout(request) {
        native.requests.push(request);
        return request.type === "query" ? null : native.reply;
      },
    };
  `,
};
registerHooks({
  resolve(specifier, context, next) {
    if (context.parentURL?.split("?")[0] === module.href && Object.hasOwn(imports, specifier)) {
      return {
        url: `data:text/javascript,${encodeURIComponent(imports[specifier])}`,
        shortCircuit: true,
      };
    }
    return next(specifier, context);
  },
});

const viewportEvents = new EventTarget();
globalThis.window = Object.assign(viewportEvents, { devicePixelRatio: 1 });
globalThis.document = { documentElement: { clientWidth: 368, clientHeight: 555 } };
globalThis.ResizeObserver = class {
  constructor(callback) {
    native.resize = callback;
  }
  observe() {}
  disconnect() {}
};

const flush = () => new Promise(setImmediate);
const href = "skin://classic/tokens.css";
const snapshot = (revision, mode = "authored", viewport = [368, 555]) => ({
  key: {
    surfaceIncarnation: "1",
    documentEpoch: "1",
    skinContentKey: href,
    geometryRevision: String(revision),
    scale: 1,
  },
  mode,
  viewport,
});

async function load(name) {
  native.requests.length = 0;
  native.reply = null;
  document.documentElement.clientWidth = 368;
  globalThis.window = Object.assign(new EventTarget(), { devicePixelRatio: 1 });
  document.documentElement.clientHeight = 555;
  return import(`${module.href}?${name}`);
}

test("a viewport that disagrees with the served snapshot shows the same skin reflowed", async () => {
  const layout = await load("mismatch");
  const viewport = { width: 368, height: 555, devicePixelRatio: 1 };
  assert.equal(layout.layoutModeFor(snapshot(1), viewport), "authored");
  assert.equal(layout.layoutModeFor(snapshot(1), { ...viewport, width: 368.4 }), "authored");
  assert.equal(layout.layoutModeFor(snapshot(1), { ...viewport, width: 369 }), "reflowed");
  assert.equal(
    layout.layoutModeFor(snapshot(1), { ...viewport, devicePixelRatio: 1.25 }),
    "reflowed"
  );
  assert.equal(layout.layoutModeFor(snapshot(1, "reflowed"), viewport), "reflowed");
});

test("a commit waits for its skin's snapshot, observed against the viewport", async () => {
  const layout = await load("pairing");
  layout.followSkinLayout();
  await flush();
  const abort = new AbortController();
  let paired;
  layout.snapshotFor(href, abort.signal).then((s) => (paired = s));
  await flush();
  assert.equal(paired, undefined);
  native.reply = snapshot(4);
  native.onLayout(snapshot(4));
  await flush();
  assert.equal(paired?.key.geometryRevision, "4");
  const observe = native.requests.find((r) => r.type === "observe");
  assert.deepEqual(observe.viewport, { width: 368, height: 555, devicePixelRatio: 1 });
});

test("an acknowledgement's reply never acknowledges again", async () => {
  const layout = await load("no-echo");
  layout.followSkinLayout();
  native.reply = snapshot(2);
  native.onLayout(snapshot(2));
  layout.commitLayout(href, snapshot(2));
  layout.committedLayout(snapshot(2));
  await flush();
  await flush();
  const acks = native.requests.filter((r) => r.type === "acknowledge");
  assert.equal(acks.length, 1);
});

test("a layout-only revision of the committed skin relays out and acknowledges, an older one is ignored", async () => {
  const layout = await load("relayout");
  layout.followSkinLayout();
  native.onLayout(snapshot(5));
  layout.commitLayout(href, snapshot(5));
  assert.equal(layout.skinLayoutMode(), "authored");
  native.onLayout(snapshot(6, "reflowed", [300, 285]));
  assert.equal(layout.skinLayoutMode(), "reflowed");
  native.onLayout(snapshot(3));
  assert.equal(layout.skinLayoutMode(), "reflowed");
  await flush();
  const acks = native.requests.filter((r) => r.type === "acknowledge");
  assert.deepEqual(
    acks.map((r) => r.key.geometryRevision),
    ["6"]
  );
});

test("a measured resize that breaks agreement routes to reflow with no native resize, and back", async () => {
  const layout = await load("measured");
  layout.followSkinLayout();
  native.onLayout(snapshot(7));
  layout.commitLayout(href, snapshot(7));
  document.documentElement.clientWidth = 340;
  native.resize();
  assert.equal(layout.skinLayoutMode(), "reflowed");
  document.documentElement.clientWidth = 368;
  native.resize();
  assert.equal(layout.skinLayoutMode(), "authored");
  assert.equal(
    native.requests.some((r) => r.type === "resize"),
    false
  );
});

test("a viewport resize settles authored geometry even without an observer callback", async () => {
  const layout = await load("viewport-event");
  const stop = layout.followSkinLayout();
  native.onLayout(snapshot(1));
  layout.commitLayout(href, snapshot(1));
  document.documentElement.clientWidth = 900;
  native.reply = snapshot(2, "authored", [900, 555]);
  window.dispatchEvent(new Event("resize"));
  native.resize();
  await flush();
  assert.equal(layout.skinLayoutMode(), "authored");
  assert.equal(native.requests.filter(({ type }) => type === "observe").length, 1);
  stop();
});
