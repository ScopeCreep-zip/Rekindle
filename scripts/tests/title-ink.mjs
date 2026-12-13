import assert from "node:assert/strict";
import { test } from "node:test";
import { titleInk } from "../../e2e/app/title-ink.ts";

const box = { left: 0, right: 32, top: 0, bottom: 16, width: 32, height: 16 };

function element(style = {}) {
  return {
    style: { overflowX: "visible", overflowY: "visible", backgroundImage: "none", ...style },
    dataset: {},
    checkVisibility: () => true,
    getBoundingClientRect: () => box,
    querySelector: () => null,
    closest: () => null,
  };
}

globalThis.innerWidth = 100;
globalThis.innerHeight = 50;
globalThis.CSS = { escape: (value) => value };
globalThis.getComputedStyle = (el) => el.style;

test("only the Host-identified, visible bitmap carries a title through its parent's art", () => {
  const bar = element({ backgroundImage: 'url("skin://bar.png")' });
  const title = element({ backgroundImage: 'url("skin://unlettered-plate.png")' });
  title.parentElement = bar;
  title.closest = (selector) => (selector === '[data-skin-node="bar"]' ? bar : null);

  assert.equal(titleInk(title), null);
  title.dataset.skinTitleArt = "bar";
  assert.deepEqual(titleInk(title), { kind: "art" });
  bar.style.backgroundImage = "none";
  assert.equal(titleInk(title), null);
});

test("the compact brand mark counts only when its SVG has visible ink in the title", () => {
  const title = element();
  const svg = element();
  const shape = element({ fill: "url(#flame)", fillOpacity: "1" });
  shape.parentElement = svg;
  svg.parentElement = title;
  title.querySelector = (selector) => (selector.includes(".skin-node-glyph-brand") ? svg : null);
  svg.querySelectorAll = () => [shape];

  assert.deepEqual(titleInk(title), { kind: "mark" });
  shape.style.fillOpacity = "0";
  assert.equal(titleInk(title), null);
  shape.style.fillOpacity = "1";
  shape.getBoundingClientRect = () => ({ ...box, left: 40, right: 72 });
  assert.equal(titleInk(title), null);
  svg.querySelectorAll = () => [];
  assert.equal(titleInk(title), null);
});

test("text must lay glyphs in the title box", () => {
  const title = element();
  const text = element({ fontSize: "11px", color: "rgb(255, 255, 255)" });
  text.textContent = "Tools";
  text.parentElement = title;
  title.querySelector = (selector) => (selector.includes(".skin-node-label-text") ? text : null);
  let rects = [box];
  globalThis.document = {
    createRange: () => ({ selectNodeContents() {}, getClientRects: () => rects }),
  };

  assert.deepEqual(titleInk(title), { kind: "text", words: "Tools" });
  rects = [];
  assert.equal(titleInk(title), null);
});
