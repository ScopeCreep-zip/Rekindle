import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { JSDOM } from "jsdom";

const css = (file) => readFileSync(new URL(`../../src/styles/${file}`, import.meta.url), "utf8");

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
