// Run with node --experimental-transform-types --test scripts/tests/reflow-stacks.mjs.
// The compact layout's kept frame stacks (ADR 0024, Linux #83): Total
// Chaos's buddy list at 368 x 555 laid its friends heading on the MenuBar's
// crossbar and its actions over the BottomBar, because the flow ran from the
// body's top knowing nothing of the frame rows the Host keeps. The Host
// serves their reach (`SkinReflow.stacks`); the flow keeps it, lays its
// title row and tabs within the head stack, its actions within the foot and
// the content and composer between.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const read = (path) => readFileSync(new URL(`../../${path}`, import.meta.url), "utf8");
const strip = (css) => css.replace(/\/\*[\s\S]*?\*\//g, "");
const rule = (css, selector) =>
  [...strip(css).matchAll(/([^{};]+)\{([^{}]*)\}/g)]
    .filter((m) => m[1].split(",").some((s) => s.trim() === selector))
    .map((m) => m[2])
    .join(";");

test("the flow keeps the stacks the Host serves", () => {
  assert.match(read("src/ipc/commands/dto_skin_reflow.ts"), /stacks\?: ReflowStacks;/);
  assert.match(read("src/components/skin-tree/reflow.ts"), /stacks: reflow\.stacks,/);
});

test("the head and foot hold their stacks' reach past the body's start", () => {
  const css = read("src/styles/skin-reflow.css");
  assert.match(
    rule(css, ".skin-reflow-head"),
    /min-block-size:\s*calc\(var\(--reflow-head, 0px\) - var\(--reflow-edge\) - 4px\)/
  );
  assert.match(
    rule(css, ".skin-reflow-foot"),
    /min-block-size:\s*calc\(var\(--reflow-foot, 0px\) - var\(--reflow-edge\) - 4px\)/
  );
  // The body starts past the frame's edge (its grip zone where it has
  // grips) and its own 4 px padding.
  assert.match(rule(css, ".skin-reflow"), /--reflow-edge:\s*1px/);
  assert.match(
    rule(css, ".skin-reflow:has(> .skin-reflow-grip)"),
    /--reflow-edge:\s*var\(--reflow-grip-zone\)/
  );
  assert.match(rule(css, ".skin-reflow-body"), /(?<![-\w])padding:\s*4px/);
});

test("the title row and tabs stand in the head, the actions in the foot", () => {
  const tsx = read("src/components/skin-tree/ReflowLayout.tsx");
  assert.match(tsx, /"--reflow-head": `\$\{props\.flow\.stacks\?\.head \?\? 0\}px`/);
  assert.match(tsx, /"--reflow-foot": `\$\{props\.flow\.stacks\?\.foot \?\? 0\}px`/);
  const head = tsx.slice(
    tsx.indexOf('<div class="skin-reflow-head">'),
    tsx.indexOf("</div>\n        <For")
  );
  assert.match(head, /skin-reflow-titlebar/);
  assert.match(head, /section: "tabs"/);
  assert.match(tsx, /<div class="skin-reflow-foot">\{section\(\{ section: "actions"/);
});
