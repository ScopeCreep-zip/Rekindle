import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";
import { JSDOM } from "jsdom";
import { build } from "vite";

const css = (file) => readFileSync(new URL(`../../src/styles/${file}`, import.meta.url), "utf8");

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
  Object.assign(globalThis, {
    window,
    document: window.document,
    Element: window.Element,
    MutationObserver: window.MutationObserver,
    ResizeObserver: class {
      observe() {}
      disconnect() {}
    },
  });
  const { mountGeometry } = await import(pathToFileURL(script));
  const { commit, dispose } = mountGeometry(document.querySelector("main"), {
    window: "main",
    menus: { menus: [] },
    root: [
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
    commit({ ...snapshot, mode: "authored" });
    assert.ok(document.querySelector('.app-frame[data-skin-window="main"] > .skin-tree'));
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
});

test("an uncovered menu caption contributes to the authored title's intrinsic size", (t) => {
  const { window } = new JSDOM(`
    <style>${css("skin-tree.css")}</style>
    <div class="skin-tree">
      <button data-skin-role="menuTitle"><span class="skin-node-label">Tools</span></button>
      <button data-skin-role="menuTitle"><span class="skin-node-label" data-cover>Help</span></button>
    </div>
  `);
  t.after(() => window.close());
  const [caption, cover] = window.document.querySelectorAll(".skin-node-label");
  assert.equal(window.getComputedStyle(caption).position, "relative");
  assert.equal(window.getComputedStyle(cover).position, "absolute");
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
