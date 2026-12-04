// Run with node --experimental-transform-types --test scripts/tests/device-notice-tone.mjs.
// Linux #83 (states, finding 3): the healthy "This device is enrolled." read
// red. The Host sends this device's standing as a status kind
// (`deviceStatus`: "enrolled" | "needsReenrol"); the notice carries that kind
// and only the standing that needs action takes the error role. An enrolled
// device's notice, and the Host's reason beside a disabled button, are
// neutral.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const css = readFileSync(
  new URL("../../src/styles/theme/13-bulk-message-delete-mod-selection-.css", import.meta.url),
  "utf8"
).replace(/\/\*[\s\S]*?\*\//g, "");
const tsx = readFileSync(
  new URL("../../src/components/community/CommunityDeviceStatus.tsx", import.meta.url),
  "utf8"
);

/** The colour each single selector naming the notice sets. */
function colours() {
  const out = {};
  for (const m of css.matchAll(/([^{};]+)\{([^{}]*)\}/g)) {
    const colour = /(?<![-\w])color\s*:\s*([^;]+)/.exec(m[2])?.[1].trim();
    if (!colour) continue;
    for (const part of m[1].split(",").map((s) => s.trim())) {
      if (part.includes("community-device-notice")) out[part] = colour;
    }
  }
  return out;
}

test("the notice's own colour is neutral, the error role only for needsReenrol", () => {
  const c = colours();
  assert.ok(c[".community-device-notice"], "no rule colours .community-device-notice");
  assert.doesNotMatch(c[".community-device-notice"], /danger|error/);
  assert.match(
    c['.community-device-notice[data-device-status="needsReenrol"]'] ?? "",
    /danger-text/,
    "a device that must re-enrol is not drawn in the error role"
  );
});

test("the status notice carries the Host's status kind", () => {
  const fn = /data-device-status=\{(\w+)\(\)\}/.exec(tsx)?.[1];
  assert.ok(fn, "the notice has no data-device-status");
  assert.match(tsx, new RegExp(`const ${fn} = \\(\\) =>[^;]*\\.deviceStatus`));
});
