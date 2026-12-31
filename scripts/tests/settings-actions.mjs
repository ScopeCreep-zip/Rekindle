// Run with node --experimental-transform-types --test scripts/tests/settings-actions.mjs.
// A refused settings change is shown in the Host's words, never swallowed
// (lead, 2026-11-28: thin frontend, backend-owned policy), and the stored
// value shown is only ever the Host's answer.
import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { test } from "node:test";

const module = new URL("../../src/actions/settings.actions.ts", import.meta.url);
const host = { refuse: null, answer: {}, toasts: [], state: [] };
globalThis.host = host;

// Every command answers the Host's value, or throws the Host's refusal.
const call = (name) => `async ${name}(...args) {
  if (host.refuse) throw host.refuse;
  return host.answer.${name};
}`;
const imports = {
  "../ipc/commands": `
    export const commands = {
      ${["getPreferences", "setPreferences", "setAutoAway", "setGameDetection", "setAvatar", "checkForUpdates", "getNetworkStatus", "getGameStatus"].map(call).join(",\n")}
    };
  `,
  "../ipc/commands/system": `export const asImageKind = (mime) => (mime === "image/png" ? "png" : null);`,
  "../stores/settings.store": `export function setSettingsState(patch) { host.state.push(patch); }`,
  "../stores/toast.store": `export function addToast(message, type) { host.toasts.push({ message, type }); return host.toasts.length; }`,
};
registerHooks({
  resolve(specifier, context, next) {
    if (context.parentURL?.split("?")[0] === module.href) {
      if (Object.hasOwn(imports, specifier)) {
        return { url: `data:text/javascript,${encodeURIComponent(imports[specifier])}`, shortCircuit: true };
      }
      // The one function that words an error is run as it is.
      if (specifier === "../utils/error") return next("../utils/error.ts", context);
    }
    return next(specifier, context);
  },
});

const actions = await import(module.href);
const REFUSAL = "Rejected by the Host: the change was not reviewed";

function reset(refuse = null) {
  host.refuse = refuse;
  host.toasts.length = 0;
  host.state.length = 0;
}

test("a refused auto-away change shows the Host's words and leaves the shown value alone", async () => {
  reset(new Error(REFUSAL));
  await actions.handleSetAutoAway(0);
  assert.deepEqual(host.state, []);
  assert.equal(host.toasts.length, 1);
  assert.equal(host.toasts[0].type, "error");
  assert.match(host.toasts[0].message, /^Auto-away not changed: /);
  assert.ok(host.toasts[0].message.includes(REFUSAL), host.toasts[0].message);
});

test("an answered auto-away change shows what the Host stored, with no toast", async () => {
  reset();
  host.answer.setAutoAway = { autoAwayMinutes: 0 };
  await actions.handleSetAutoAway(0);
  assert.deepEqual(host.state, [{ autoAwayMinutes: 0 }]);
  assert.deepEqual(host.toasts, []);
});

test("every settings action shows a refusal in the Host's words", async () => {
  const cases = [
    ["handleLoadSettings", [], "Settings not read: "],
    ["handleSaveSettings", [{ notifications: true }], "Settings not changed: "],
    ["handleSetGameDetection", [true], "Game detection not changed: "],
    ["handleSetAvatar", [[1], "image/png"], "Avatar not changed: "],
    ["handleCheckForUpdates", [], "Update check failed: "],
    ["handleGetNetworkStatus", [], "Network status not read: "],
    ["handleGetGameStatus", [], "Game status not read: "],
  ];
  for (const [name, args, prefix] of cases) {
    // As the window throws it, and as the Host's `CommandError` arrives.
    for (const refusal of [
      new Error(REFUSAL),
      { type: "failed", data: { code: 409, message: REFUSAL, remediation: null } },
    ]) {
      reset(refusal);
      await actions[name](...args);
      assert.deepEqual(host.toasts, [{ message: prefix + REFUSAL, type: "error" }], name);
      assert.deepEqual(host.state, [], `${name} changed the shown settings on a refusal`);
    }
  }
});

test("a failed update check is not read as up to date", async () => {
  reset(new Error(REFUSAL));
  assert.equal(await actions.handleCheckForUpdates(), null);
  reset();
  host.answer.checkForUpdates = false;
  assert.equal(await actions.handleCheckForUpdates(), false);
});
