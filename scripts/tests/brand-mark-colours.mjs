// Run with node --experimental-transform-types --test scripts/tests/brand-mark-colours.mjs.
// The Rekindle mark draws its shape in the pack's colours (item 12a): no
// drawing of it carries a colour of its own (the old fixed flame), every
// stop and the word take a `--mark-*` tone, every placement sets every tone
// from its `mark.*` tokens, and each drawing names its gradients per
// instance.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const read = (path) => readFileSync(new URL(`../../${path}`, import.meta.url), "utf8");
const glyphs = read("src/components/skin-tree/BrandGlyphs.tsx");
const sources = [
  "src/assets/brand/rekindle-mark.svg",
  "src/assets/brand/rekindle-mark-small.svg",
  "src/assets/brand/rekindle-wordmark.svg",
].map((path) => [path, read(path)]);
const sheet = read("src/styles/skin-tree.css");

const PLACEMENTS = ["main", "chat", "popup", "title", "menu"];
const TONES = ["start", "mid", "end", "highlight", "shadow", "word"];
const COLOUR = /#[0-9a-f]{3,8}\b|\brgba?\(|\bhsla?\(|\bcurrentcolor\b/i;

test("no drawing of the mark carries a colour of its own", () => {
  for (const [path, text] of [["BrandGlyphs.tsx", glyphs], ...sources]) {
    assert.doesNotMatch(text, COLOUR, path);
    assert.doesNotMatch(text, /stop-color="/, `${path}: a stop with a fixed colour`);
  }
});

test("every stop and the word take a --mark-* tone", () => {
  for (const [path, text] of sources) {
    const stops = text.match(/<stop\b[^>]*>/g) ?? [];
    assert.ok(stops.length > 0, path);
    for (const stop of stops) {
      assert.match(
        stop,
        /style="stop-color: var\(--mark-(start|mid|end|highlight|shadow)\)"/,
        stop
      );
    }
  }
  assert.match(sources[2][1], /id="rk-word" style="fill: var\(--mark-word\)"/);
  assert.match(glyphs, /class=\{`rk-tone-\$\{tone\}`\}/);
  assert.match(glyphs, /class="rk-word"/);
  for (const tone of TONES.slice(0, 5)) {
    assert.match(
      sheet,
      new RegExp(`\\.rk-tone-${tone} \\{\\s*stop-color: var\\(--mark-${tone}\\);`)
    );
  }
  assert.match(sheet, /\.rk-word \{\s*fill: var\(--mark-word\);/);
});

test("every placement sets every tone from its own mark tokens", () => {
  for (const placement of PLACEMENTS) {
    for (const tone of TONES) {
      assert.match(
        sheet,
        new RegExp(`--mark-${tone}: var\\(--color-xfire-mark-${placement}-${tone}\\);`),
        `${placement}.${tone}`
      );
    }
  }
  // Each `--mark-*` is set only from a mark token: never a fallback colour.
  for (const m of sheet.matchAll(/--mark-[a-z]+: ([^;]+);/g)) {
    assert.match(m[1], /^var\(--color-xfire-mark-[a-z]+-[a-z]+\)$/, m[0]);
  }
});

test("each drawing names its gradients per instance", () => {
  assert.match(glyphs, /createUniqueId\(\)/);
  assert.doesNotMatch(glyphs, /id="rk/, "a literal gradient id is shared by every instance");
  assert.doesNotMatch(glyphs, /url\(#rk/);
});
