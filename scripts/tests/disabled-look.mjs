// Run with node --experimental-transform-types --test scripts/tests/disabled-look.mjs.
// Linux #83 (states, finding 2): disabled actions drew a dashed outline over
// the pack's own art (Symbiosis's Enter/Delete, the popups' Voice and Join,
// Re-enrol), a debug-looking box. A disabled control wears the skin's
// disabled look instead: the pack's disabled art, the Host's dimmed copy,
// the dimmed shell node, or the app button's text.disabled label on the
// unfilled bg.secondary ground; `aria-disabled`/`disabled` carry the state
// (WCAG 4.1.2). Over every sheet the app imports, no rule for a disabled
// state draws a dashed or dotted outline or border, and the dimmed shell
// node and the unfilled app button are still drawn differently.
import assert from "node:assert/strict";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

const root = new URL("../../src/styles/", import.meta.url).pathname;

function sheets(dir) {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    return statSync(path).isDirectory() ? sheets(path) : name.endsWith(".css") ? [path] : [];
  });
}

/** Each innermost rule: its selector list and its declarations. */
function rules(css) {
  const bare = css.replace(/\/\*[\s\S]*?\*\//g, "");
  return [...bare.matchAll(/([^{};]+)\{([^{}]*)\}/g)].map((m) => ({
    selector: m[1].trim(),
    body: m[2],
  }));
}

const all = sheets(root).flatMap((file) =>
  rules(readFileSync(file, "utf8")).map((r) => ({ ...r, file: file.slice(root.length) }))
);
const DISABLED = /:disabled|aria-disabled="true"|\[disabled\]|data-disabled-by/;

test("no disabled state draws a dashed or dotted outline or border", () => {
  const dashed = all.filter(
    (r) =>
      DISABLED.test(r.selector) && /(outline|border)[\w-]*\s*:[^;]*\b(dashed|dotted)\b/.test(r.body)
  );
  assert.deepEqual(
    dashed.map((r) => `${r.file}: ${r.selector.replace(/\s+/g, " ")}`),
    []
  );
});

test("a shell-disabled skin node is still drawn dimmed", () => {
  assert.ok(
    all.some(
      (r) =>
        r.selector.includes('[data-disabled-by="shell"][aria-disabled="true"]') &&
        /opacity\s*:\s*0?\.\d/.test(r.body)
    ),
    "no dimming rule for a shell-disabled node"
  );
});

test("a disabled app button keeps its text.disabled label", () => {
  assert.ok(
    all.some(
      (r) =>
        r.selector.includes(".form-btn-secondary") &&
        DISABLED.test(r.selector) &&
        /(?<![-\w])color\s*:\s*var\(--color-xfire-text-disabled\)/.test(r.body)
    ),
    "no text.disabled label for a disabled app button"
  );
});
