// Plan E7.14 proof-run protocol (4): the rule proof-run.ts applies to a
// failed spec run, and the seeded registry it applies it with.

import assert from "node:assert/strict";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { test } from "node:test";
import { classify, loadRegistry, matches, rerunVerdict } from "../../e2e/app/proof-classify.ts";
import { errorText } from "../../e2e/app/proof-results.ts";

const entry = (over) => ({
  id: "friend-dm-receipt-route",
  spec: "peers/friend-dm.e2e.ts",
  test: "delivers a DM from Alice to Bob",
  signature: "never reached delivered \\(last: sent\\)",
  cause: "c",
  owner: "#89",
  platform: "linux",
  rate: "r",
  cascade: false,
  confirmed: true,
  ...over,
});
const failure = (over) => ({
  spec: "peers/friend-dm.e2e.ts",
  test: "delivers a DM from Alice to Bob",
  error:
    'the sender\'s own "dm a→b 17" never reached delivered (last: sent); states in order: clock → sent',
  ...over,
});

test("a failure is known only with its spec, case, signature and platform all matching", () => {
  const e = entry();
  assert.equal(matches(e, failure(), "linux"), true);
  assert.equal(
    matches(e, failure(), "darwin"),
    false,
    "an entry seen on Linux does not hold on macOS"
  );
  assert.equal(matches(e, failure({ spec: "peers/own-message-ticks.e2e.ts" }), "linux"), false);
  assert.equal(matches(e, failure({ test: "delivers Bob's reply to Alice" }), "linux"), false);
  assert.equal(
    matches(
      e,
      failure({ error: 'the sender\'s own "dm a→b 17" reached delivered, then reverted to sent' }),
      "linux"
    ),
    false,
    "a different failure in the same case is not the known one"
  );
  assert.equal(matches(entry({ platform: "both" }), failure(), "darwin"), true);
});

test("a title's * stands for the part the spec fills in, and nothing more", () => {
  const e = entry({
    spec: "solo/friend-row-stable.e2e.ts",
    test: "*: Cara's row keeps its element",
    signature: '^\\+\\s+"role": "none",?$',
  });
  const f = {
    spec: "solo/friend-row-stable.e2e.ts",
    test: "onyx: Cara's row keeps its element",
    error: '-   "role": "heading",\n+   "role": "none",',
  };
  assert.equal(matches(e, f, "linux"), true);
  assert.equal(
    matches(e, { ...f, test: "onyx: Cara's row keeps its element, and more" }, "linux"),
    false
  );
  assert.equal(
    matches(e, { ...f, error: '-   "rowKept": true,\n+   "rowKept": false,' }, "linux"),
    false
  );
});

test("a run is known only when every failure matches an entry", () => {
  const known = classify([failure()], [entry()], "linux");
  assert.equal(known.kind, "known");
  assert.deepEqual(
    known.entries.map((e) => e.id),
    ["friend-dm-receipt-route"]
  );
  const other = failure({
    test: "delivers Bob's reply to Alice",
    error: "Bob's reply never arrived",
  });
  const mixed = classify([failure(), other], [entry()], "linux");
  assert.equal(mixed.kind, "new");
  assert.deepEqual(mixed.unmatched, [other]);
});

test("a cascade entry covers the spec's later failures, and only after it matched", () => {
  const logout = entry({
    id: "logout",
    spec: "peers/own-message-ticks.e2e.ts",
    test: "Bob logs out",
    signature: "intent dialog stayed open after commit",
    cascade: true,
  });
  const first = {
    spec: "peers/own-message-ticks.e2e.ts",
    test: "Bob logs out",
    error: "intent dialog stayed open after commit",
  };
  const later = {
    spec: "peers/own-message-ticks.e2e.ts",
    test: "Bob unlocks",
    error: "no window handle matched",
  };
  assert.equal(classify([first, later], [logout], "linux").kind, "known");
  const before = classify([later, first], [logout], "linux");
  assert.equal(before.kind, "new", "a failure before the cascading one is not covered by it");
  assert.equal(classify([first, later], [{ ...logout, cascade: false }], "linux").kind, "new");
});

test("a failed run with no recorded failure is new", () => {
  assert.equal(classify([], [entry()], "linux").kind, "new");
});

test("any failed rerun blocks; three passes are a new intermittent", () => {
  assert.equal(rerunVerdict([true, true, true]), "new: intermittent 3/3 pass");
  assert.equal(rerunVerdict([true, false, true]), "new: repeated");
  assert.equal(rerunVerdict([false, false, false]), "new: repeated");
  assert.equal(rerunVerdict([]), "new: repeated");
});

test("an error's colour codes are taken out before matching", () => {
  const coloured = new Error(`\u001b[31m+   "row": false,\u001b[39m`);
  assert.equal(errorText(coloured), '+   "row": false,');
});

test("the seeded registry loads, and every entry has an owner and a signature that compiles", () => {
  const entries = loadRegistry();
  assert.ok(entries.length >= 18);
  for (const e of entries) {
    assert.ok(e.owner.trim(), `${e.id}: no owner`);
    assert.doesNotThrow(() => new RegExp(e.signature, "m"));
  }
});

test("a registry entry missing a field, or reusing an id, is refused", () => {
  const dir = mkdtempSync(path.join(tmpdir(), "registry-"));
  const file = path.join(dir, "r.json");
  const { owner: _owner, ...noOwner } = entry();
  writeFileSync(file, JSON.stringify({ entries: [noOwner] }));
  assert.throws(() => loadRegistry(file), /has no "owner"/);
  writeFileSync(file, JSON.stringify({ entries: [entry(), entry()] }));
  assert.throws(() => loadRegistry(file), /used twice/);
});
