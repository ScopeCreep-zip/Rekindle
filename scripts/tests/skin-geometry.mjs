import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";
import { JSDOM } from "jsdom";
import { build } from "vite";
import { authoredTitles } from "../../e2e/app/authored-titles.ts";

const css = (file) => readFileSync(new URL(`../../src/styles/${file}`, import.meta.url), "utf8");

test("the authored titles probe checks graphic titles and still rejects missing ink", (t) => {
  const { window } = new JSDOM(`
    <div class="skin-tree">
      <div data-skin-node="menu-plate" style="background-image: url('skin://localhost/menu.png')">
        <button class="skin-menu" data-skin-node="help" data-skin-role="menuTitle" aria-label="Help">
        </button>
      </div>
      <button class="skin-menu" data-skin-node="file" data-skin-role="menuTitle" aria-label="Rekindle">
        <span class="skin-node-label skin-node-glyph" title="Rekindle">
          <svg class="skin-node-glyph-svg"><path d="M0 0 L8 8 L8 0 Z"/></svg>
        </span>
      </button>
      <button class="skin-menu" data-skin-node="broken" data-skin-role="menuTitle" aria-label="Tools">
        <span class="skin-node-label"><span class="skin-node-label-text"></span></span>
      </button>
      <button class="skin-menu" data-skin-node="absent" data-skin-role="menuTitle" aria-label="Tools">
      </button>
    </div>
  `);
  t.after(() => window.close());
  window.Element.prototype.getBoundingClientRect = () => new window.DOMRect(5, 5, 24, 18);
  const computedStyle = window.getComputedStyle.bind(window);
  t.mock.method(window, "getComputedStyle", (element, pseudo) => {
    if (pseudo) return { backgroundImage: "none" };
    return computedStyle(element);
  });
  const saved = Object.getOwnPropertyDescriptors(globalThis);
  const globals = {
    document: window.document,
    innerWidth: window.innerWidth,
    innerHeight: window.innerHeight,
    getComputedStyle: window.getComputedStyle.bind(window),
  };
  Object.assign(globalThis, globals);
  t.after(() => {
    for (const key of Object.keys(globals)) {
      if (saved[key]) Object.defineProperty(globalThis, key, saved[key]);
      else delete globalThis[key];
    }
  });
  const root = [
    { id: "help" },
    { id: "file", label: { text: "Rekindle", glyph: "rekindleMarkSmall" } },
    { id: "broken", label: { text: "Tools" } },
    { id: "absent" },
  ];
  assert.deepEqual(authoredTitles(root).blank, ["broken (menuTitle)", "absent (menuTitle)"]);
});

test("the compact state-only group uses its interactive owner's box", (t) => {
  const { window } = new JSDOM(`
    <style>${css("skin-reflow.css")}</style>
    <div class="skin-reflow">
      <div data-skin-node="tab" role="button">
        <div data-skin-node="pager" data-reflow-show="group"></div>
        <div data-skin-node="row" data-reflow-show="group">
          <div data-skin-node="child" data-skin-on="click"></div>
        </div>
      </div>
    </div>
  `);
  t.after(() => window.close());
  const pager = window.getComputedStyle(window.document.querySelector('[data-skin-node="pager"]'));
  assert.equal(pager.position, "absolute");
  assert.equal(pager.inset, "0px");
  assert.equal(pager.pointerEvents, "none");
  const row = window.getComputedStyle(window.document.querySelector('[data-skin-node="row"]'));
  assert.equal(row.position, "relative");
});

test("compact slots use plain buttons and keep the empty talking-state box", async (t) => {
  const { window } = new JSDOM(`
    <style>
      @layer components, a11y;
      ${css("skin-reflow.css")}
      @layer components {
        .chat-window .chat-call-btn, .chat-window .message-input-send-btn {
          border-image-source: url(pack.png);
        }
      }
      @layer a11y {
        .chat-window .chat-call-btn[aria-pressed] {
          border-image-source: url(pack-still.png);
        }
      }
    </style>
    <div class="chat-window">
      <div class="skin-reflow">
        <div data-skin-node="title" data-reflow-show="group">
          <div data-skin-node="talk" data-skin-role="talkingState" data-reflow-show="group"></div>
        </div>
        <div data-skin-node="chat" data-skin-role="slot:chatArea">
          <button class="chat-call-btn" aria-pressed="true">Call</button>
        </div>
        <div data-skin-node="composer" data-skin-role="slot:chatEdit">
          <button class="message-input-send-btn">Send</button>
        </div>
      </div>
      <button class="chat-call-btn">Authored call</button>
    </div>
  `);
  t.after(() => window.close());
  const style = (selector) => window.getComputedStyle(window.document.querySelector(selector));
  await t.test("the empty talking state keeps a box", () => {
    assert.equal(style('[data-skin-node="talk"]').minInlineSize, "24px");
    assert.equal(style('[data-skin-node="talk"]').minBlockSize, "24px");
  });
  await t.test("compact Call leaves the pack border image on authored Call", () => {
    assert.equal(style(".skin-reflow .chat-call-btn").borderImageSource, "none");
    assert.equal(style(".chat-window > .chat-call-btn").borderImageSource, 'url("pack.png")');
  });
  await t.test("compact Send suppresses the pack border image", () => {
    assert.equal(style(".message-input-send-btn").borderImageSource, "none");
  });
});

test("the served skin commits presentation and renders authored text geometry", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "rekindle-skin-geometry-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const entry = fileURLToPath(new URL("./fixtures/skin-geometry.tsx", import.meta.url));
  const bundle = await build({
    logLevel: "silent",
    build: { write: false, minify: false, lib: { entry, formats: ["es"] } },
  });
  const chunk = bundle[0].output.find((file) => file.type === "chunk" && file.isEntry);
  const script = join(dir, "skin-geometry.mjs");
  await writeFile(script, chunk.code);
  const { window } = new JSDOM("<main></main>", { url: "https://tauri.localhost/" });
  t.after(() => window.close());
  const fitCallbacks = new Map();
  Object.assign(globalThis, {
    window,
    document: window.document,
    Element: window.Element,
    MutationObserver: window.MutationObserver,
    ResizeObserver: class {
      constructor(callback) {
        this.callback = callback;
      }
      observe(element) {
        fitCallbacks.set(element, this.callback);
      }
      disconnect() {}
    },
  });
  const { mountGeometry } = await import(pathToFileURL(script));
  const { commit, dispose } = mountGeometry(document.querySelector("main"), {
    window: "main",
    menus: { menus: [] },
    root: [
      {
        id: "covered-title",
        role: { kind: "menuTitle" },
        label: { text: "Rekindle", cover: [0, 0, 44, 14] },
      },
      {
        id: "tab",
        role: { kind: "tab", key: "communities" },
        label: {
          text: "Communities",
          cover: [22, 5, 22, 8],
          style: {
            sizePx: 8,
            weight: 700,
            color: "#1F76BD",
            align: "centre",
            textBox: [6, 3, 53, 12],
          },
        },
      },
      {
        id: "display-name",
        role: { kind: "nameField" },
        inset: { left: 0, right: 54, maxWidth: 151 },
      },
    ],
    reflow: { nodes: [{ id: "tab", section: "tabs", show: "text" }] },
  });
  t.after(dispose);
  await t.test("the renderer commits the frame selector and tree together", () => {
    const snapshot = {
      key: {
        skinContentKey: "skin://localhost/test/tokens.css",
        documentEpoch: "1",
        surfaceIncarnation: "1",
        geometryRevision: "1",
        scale: 1,
      },
      viewport: [0, 0],
      mode: "reflowed",
    };
    commit(snapshot);
    assert.ok(document.querySelector('.app-frame[data-skin-layout="reflowed"] > .skin-reflow'));
    assert.equal(document.querySelector("[data-skin-window]"), null);
    const viewportWidth = (width) =>
      Object.defineProperty(document.documentElement, "clientWidth", {
        value: width,
        configurable: true,
      });
    viewportWidth(777);
    commit({ ...snapshot, mode: "authored", viewport: [777, 0] });
    const tree = document.querySelector('.app-frame[data-skin-window="main"] > .skin-tree');
    assert.ok(tree);
    assert.equal(tree.style.getPropertyValue("--skin-viewport-width"), "777px");
    viewportWidth(900);
    commit({ ...snapshot, mode: "authored", viewport: [900, 0] });
    assert.equal(tree.style.getPropertyValue("--skin-viewport-width"), "900px");
    delete document.documentElement.clientWidth;
  });
  commit(null);
  await new Promise(setImmediate);
  await t.test("authored tab text gets its own box independently of the bitmap cover", () => {
    const tab = document.querySelector('[data-skin-node="tab"]');
    const text = tab.querySelector(".skin-node-label-text").parentElement;
    const cover = tab.querySelector(".skin-node-label-cover");
    assert.equal(text.style.getPropertyValue("--label-w"), "53px");
    assert.equal(text.style.getPropertyValue("--label-size"), "8px");
    assert.equal(cover.style.getPropertyValue("--label-w"), "22px");
  });
  await t.test("the name field carries the served maximum to its text and editor", () => {
    const name = document.querySelector('[data-skin-node="display-name"]');
    assert.equal(name.style.getPropertyValue("--field-max-width"), "151px");
  });
  await t.test("a fitted label keeps its size stable through resize delivery", async (fit) => {
    const label = document.querySelector('[data-skin-node="covered-title"] .skin-node-label');
    const update = fitCallbacks.get(label);
    let available = 44;
    const natural = () => (label.hasAttribute("data-tight") ? 41 : 45);
    Object.defineProperty(label, "clientWidth", { get: () => available });
    Object.defineProperty(label.firstElementChild, "clientWidth", { get: () => available });
    Object.defineProperty(label.firstElementChild, "scrollWidth", { get: natural });
    const original = Object.getOwnPropertyDescriptor(globalThis, "getComputedStyle");
    globalThis.getComputedStyle = () => ({ fontSize: label.hasAttribute("data-tight") ? "10px" : "11px" });
    fit.after(() => {
      if (original) Object.defineProperty(globalThis, "getComputedStyle", original);
      else delete globalThis.getComputedStyle;
    });
    fit.mock.method(document, "createRange", () => ({
      selectNodeContents() {},
      getBoundingClientRect: () => ({ width: natural() }),
    }));
    update();
    await new Promise(setImmediate);
    assert.ok(label.hasAttribute("data-tight"));
    // Observe rendered mutations over two deliveries, including the
    // attempt to reset to the larger font between them.
    const mutations = [];
    const observer = new window.MutationObserver((records) => mutations.push(...records));
    observer.observe(label, { attributeFilter: ["data-tight"] });
    fit.after(() => observer.disconnect());
    update();
    await new Promise(setImmediate);
    assert.equal(mutations.length, 0);
    available = 50;
    update();
    await new Promise(setImmediate);
    assert.ok(!label.hasAttribute("data-tight"));
  });
});

test("an uncovered menu caption contributes to the authored title's intrinsic size", (t) => {
  const { window } = new JSDOM(`
    <style>${css("skin-tree.css")}</style>
    <div class="skin-tree">
      <button data-skin-role="menuTitle"><span class="skin-node-label">Tools</span></button>
      <button data-skin-role="menuTitle">
        <span class="skin-node-label" data-text-box>Help</span>
      </button>
      <button data-skin-role="menuTitle"><span class="skin-node-label" data-cover>Help</span></button>
    </div>
  `);
  t.after(() => window.close());
  const [caption, styledCaption, cover] = window.document.querySelectorAll(".skin-node-label");
  assert.equal(window.getComputedStyle(caption).position, "relative");
  assert.equal(window.getComputedStyle(styledCaption).position, "relative");
  assert.equal(window.getComputedStyle(cover).position, "absolute");
});

test("a tab caption contains overflow at its served box and ellipsizes the word", (t) => {
  const { window } = new JSDOM(`
    <style>${css("skin-tree.css")}</style>
    <div class="skin-tree">
      <div data-skin-node="tab" data-skin-role="tab:communities" role="tab" tabindex="0">
        <span class="skin-node-label" data-text-box>
          <span class="skin-node-label-text">Communities</span>
        </span>
      </div>
    </div>
  `);
  t.after(() => window.close());
  window.document.querySelector('[role="tab"]').focus();
  const box = window.document.querySelector(".skin-node-label");
  const word = window.getComputedStyle(box.firstElementChild);
  assert.equal(word.textOverflow, "ellipsis");
  assert.equal(word.display, "block");
  assert.equal(window.getComputedStyle(box).overflow, "hidden");
});

test("the reflow views role stretches its children even though it contains skin nodes", (t) => {
  const { window } = new JSDOM(`
    <style>${css("skin-reflow.css")}</style>
    <div class="skin-reflow">
      <div data-skin-node="TabbedControl" data-skin-role="views">
        <div data-skin-node="BuddyView" data-skin-role="view:friends"></div>
      </div>
    </div>
  `);
  t.after(() => window.close());
  const views = window.document.querySelector('[data-skin-role="views"]');
  const style = window.getComputedStyle(views);
  assert.equal(style.display, "flex");
  assert.equal(style.flexDirection, "column");
  assert.equal(style.flexWrap, "nowrap");
  assert.equal(style.alignItems, "stretch");
});

test("the community keeps both rails beside the channel by default and stacks the current rails in compact layout", (t) => {
  const { window } = new JSDOM(`
    <style>
      ${css("theme/02-form-primitives.css")}
      ${css("theme/12-channel-settings-inline-slowmode-t.css")}
      ${css("skin-reflow.css")}
    </style>
    <div class="skin-reflow">
      <div class="skin-reflow-body">
        <div data-skin-role="slot:chatArea" data-skin-node="ChatArea">
          <div class="community-layout">
            <div class="community-sidebar"></div>
            <div class="community-main"></div>
            <div class="right-panel"></div>
          </div>
        </div>
      </div>
    </div>
  `);
  t.after(() => window.close());
  const { document } = window;
  const layout = document.querySelector(".community-layout");
  const slot = layout.parentElement;
  assert.equal(window.getComputedStyle(layout).display, "flex");
  assert.notEqual(window.getComputedStyle(layout).flexDirection, "column");
  assert.equal(window.getComputedStyle(slot).overflow, "auto");
  const [sheet] = document.styleSheets;
  const compact = [...sheet.cssRules]
    .flatMap(({ cssRules }) => [...(cssRules ?? [])])
    .find((rule) => rule.conditionText?.includes("inline-size < 600px"));
  assert.ok(compact);
  const rules = [...compact.cssRules];
  assert.equal(
    rules.find((rule) => layout.matches(rule.selectorText))?.style.flexDirection,
    "column"
  );
  for (const rail of [layout.firstElementChild, layout.lastElementChild]) {
    assert.equal(rules.find((rule) => rail.matches(rule.selectorText))?.style.inlineSize, "auto");
  }
});

test("the authored community frame has no scroll container outside its panes", (t) => {
  const { window } = new JSDOM(`
    <style>
      ${css("theme/00-rules.css")}
      ${css("theme/02-form-primitives.css")}
      ${css("skin-tree.css")}
    </style>
    <div class="app-frame community-window" data-skin-window="community">
      <div class="skin-tree">
        <div data-skin-role="slot:chatArea">
          <div class="skin-slot-mount">
            <div class="community-layout">
              <div class="channel-list"></div>
              <div class="community-main"></div>
            </div>
          </div>
        </div>
      </div>
    </div>
  `);
  t.after(() => window.close());
  const style = (selector) => window.getComputedStyle(window.document.querySelector(selector));
  assert.equal(style(".community-window").overflow, "clip");
  assert.equal(style(".skin-tree").overflow, "clip");
  assert.equal(style(".community-layout").overflow, "hidden");
});
