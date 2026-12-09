import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { JSDOM } from "jsdom";
import { imageDigest } from "./brand_digest.ts";
import { packBrand } from "./brand_pack.ts";
import { inspectFrameBrand } from "./brand_probe.ts";
import { BUILTIN_DIR, members } from "./skin-pack.ts";

test("a Community frame serving original pack art fails the branding probe", () => {
  const file = "xfire-classic.rkskin";
  const zip = members(readFileSync(`${BUILTIN_DIR}/${file}`), file);
  const manifest = JSON.parse(zip.get("manifest.json").toString("utf8"));
  const titleBar = manifest.windows.chat.tree.root.find((node) => node.role.kind === "titleBar");
  const authored = titleBar.children.find((node) => node.id === "TheChatX");
  const digest = imageDigest(zip.get(authored.art.normal.middle.image));
  const brand = packBrand("xfire-classic");
  const ids = brand.expected("community");
  assert.ok(ids.includes(authored.id));
  assert.ok(brand.forbidden.includes(digest));
  const url = `skin://localhost/package/${digest}.png`;
  const dom = new JSDOM(`<main data-skin-frame="community">
    <div data-skin-node="TheChatX" style='background-image:url("${url}")'></div>
    <img src="${url}" alt="">
  </main>`);
  // jsdom has no layout or compositor. Supply the boxes and visibility of
  // a shown frame, while keeping the actual DOM, selectors and CSS values.
  const win = dom.window;
  const bounds = { x: 0, y: 0, width: 32, height: 16, left: 0, top: 0, right: 32, bottom: 16 };
  win.Element.prototype.getBoundingClientRect = () => bounds;
  win.Element.prototype.checkVisibility = () => true;
  const globals = {
    document: win.document,
    HTMLInputElement: win.HTMLInputElement,
    HTMLImageElement: win.HTMLImageElement,
    SVGElement: win.SVGElement,
    getComputedStyle: (el, pseudo) => (pseudo ? { content: "none" } : win.getComputedStyle(el)),
  };
  // The WebDriver callback also runs in a realm with these DOM globals.
  const probe = Function(...Object.keys(globals), `return (${inspectFrameBrand.toString()})`);
  try {
    const inspect = probe(...Object.values(globals));
    const { findings } = inspect(ids, brand.forbidden);
    assert.ok(findings.includes("TheChatX draws no visible Rekindle mark"));
    assert.ok(findings.includes(`TheChatX paints original pack branding (${digest})`));
    assert.ok(findings.includes(`img paints original pack branding (${digest})`));

    const logo = win.document.querySelector("[data-skin-node]");
    logo.removeAttribute("style");
    logo.innerHTML =
      '<span class="skin-node-label"><svg class="skin-node-glyph-brand"></svg></span>';
    win.document.querySelector("img").remove();
    assert.deepEqual(inspect(ids, brand.forbidden), { findings: [], glyphs: [0] });
    const requirements = { nodes: ["TheChatX"], titleStrip: false };
    logo.remove();
    assert.ok(
      inspect(ids, brand.forbidden, "body", requirements).findings.includes(
        "authored mark node TheChatX is missing or hidden"
      )
    );
    win.document.body.innerHTML =
      '<span class="xfire-titlebar-logo" hidden><svg class="skin-node-glyph-brand"></svg></span>';
    win.Element.prototype.checkVisibility = function () {
      return !this.closest("[hidden]");
    };
    assert.ok(
      inspect([], [], "body", { nodes: [], titleStrip: true }).findings.includes(
        "title strip draws no visible Rekindle mark"
      )
    );
  } finally {
    win.close();
  }
});

test("asset addresses match BLAKE3 across block and chunk boundaries", () => {
  const data = Buffer.from(Array.from({ length: 1025 }, (_, n) => n % 251));
  assert.equal(
    imageDigest(data),
    "d00278ae47eb27b34faecf67b4fe263f82d5412916c1ffd97c8cb7fb814b8444"
  );
});
