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
    export async function subscribeSkinLayout(onLayout) { native.onLayout = onLayout; }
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

globalThis.window = {
  devicePixelRatio: 1,
  innerWidth: 368,
  innerHeight: 555,
  addEventListener(type, callback) {
    assert.equal(type, "resize");
    native.resize = callback;
  },
  removeEventListener(type, callback) {
    assert.equal(type, "resize");
    if (native.resize === callback) native.resize = null;
  },
};
globalThis.document = { documentElement: { clientWidth: 368, clientHeight: 555 } };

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
  window.innerWidth = 368;
  window.innerHeight = 555;
  document.documentElement.clientWidth = 368;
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
  window.innerWidth = 340;
  document.documentElement.clientWidth = 340;
  native.resize();
  assert.equal(layout.skinLayoutMode(), "reflowed");
  assert.equal(layout.skinLayoutWidth(), 340);
  window.innerWidth = 368;
  document.documentElement.clientWidth = 368;
  native.resize();
  assert.equal(layout.skinLayoutMode(), "authored");
  assert.equal(layout.skinLayoutWidth(), 368);
  assert.equal(
    native.requests.some((r) => r.type === "resize"),
    false
  );
});

test("the authored community floor uses the native viewport even when the root is 8px narrower", async () => {
  const layout = await load("community-floor");
  window.innerWidth = 777;
  window.innerHeight = 701;
  document.documentElement.clientWidth = 769;
  document.documentElement.clientHeight = 701;
  const floor = snapshot(8, "authored", [777, 701]);
  layout.commitLayout(href, floor);
  assert.equal(layout.skinLayoutWidth(), 777);
  assert.equal(layout.skinLayoutMode(), "authored");
});
