// Plan E7.14 proof-run protocol: which configs and specs a proof run covers
// (e2e/app/proof-select.ts), as proof-run.ts reads its command line.

import assert from "node:assert/strict";
import { test } from "node:test";
import {
  configFile,
  DEFAULT_CONFIGS,
  parseArgs,
  plan,
  SETS,
  select,
} from "../../e2e/app/proof-select.ts";

const peers = [
  "peers/channel-typing.e2e.ts",
  "peers/community-live.e2e.ts",
  "peers/community-name-peer.e2e.ts",
  "peers/friend-dm.e2e.ts",
  "peers/game-lobby.e2e.ts",
  "peers/group-dm-departure.e2e.ts",
  "peers/group-invite-list.e2e.ts",
  "peers/group-voice.e2e.ts",
  "peers/own-message-ticks.e2e.ts",
];

test("no arguments run pnpm test:app's configs, every spec", () => {
  const selection = parseArgs([]);
  assert.deepEqual(selection, { configs: DEFAULT_CONFIGS, patterns: [], set: null });
  assert.deepEqual(select("peers", peers, selection), peers);
});

test("solo names wdio.conf.ts, as conf does", () => {
  assert.equal(configFile("solo"), "wdio.conf.ts");
  assert.equal(configFile("conf"), "wdio.conf.ts");
  assert.equal(configFile("devices-peers"), "wdio.devices-peers.conf.ts");
});

test("--spec keeps only the specs a pattern matches, by short or full name", () => {
  const selection = parseArgs(["peers", "--spec", "friend-dm", "--spec", "group-*"]);
  assert.deepEqual(selection.configs, ["peers"]);
  assert.deepEqual(select("peers", peers, selection), [
    "peers/friend-dm.e2e.ts",
    "peers/group-dm-departure.e2e.ts",
    "peers/group-invite-list.e2e.ts",
    "peers/group-voice.e2e.ts",
  ]);
  assert.deepEqual(select("peers", peers, parseArgs(["peers", "--spec", "peers/game-lobby"])), [
    "peers/game-lobby.e2e.ts",
  ]);
});

test("a pattern is a whole-name match: friend does not select friend-dm", () => {
  assert.deepEqual(select("peers", peers, parseArgs(["peers", "--spec", "friend"])), []);
});

test("--set network runs its configs in its order, peers first", () => {
  const selection = parseArgs(["--set", "network"]);
  assert.deepEqual(selection.configs, ["peers", "devices-peers", "solo", "devices", "budget"]);
  const solo = ["solo/zeta.e2e.ts", ...SETS.network[2][1].map((n) => `solo/${n}.e2e.ts`).reverse()];
  const chosen = select("solo", solo, selection);
  assert.equal(chosen.length, 22);
  assert.equal(chosen[0], "solo/identity.e2e.ts");
  assert.ok(!chosen.includes("solo/zeta.e2e.ts"));
});

test("--set with --spec narrows the set", () => {
  const selection = parseArgs(["--set", "network", "--spec", "friend-dm"]);
  assert.deepEqual(select("peers", peers, selection), ["peers/friend-dm.e2e.ts"]);
  assert.deepEqual(select("budget", ["budget/route-paused.e2e.ts"], selection), []);
});

test("a set that names a spec the config lacks is an error, not a silent skip", () => {
  assert.throws(
    () => select("peers", peers.slice(1), parseArgs(["--set", "network"])),
    /names channel-typing, which peers doesn't run/
  );
});

test("a bad command line is refused", () => {
  assert.throws(() => parseArgs(["--spec"]), /--spec needs a value/);
  assert.throws(() => parseArgs(["--set", "everything"]), /no spec set named everything/);
  assert.throws(() => parseArgs(["--only", "x"]), /unknown option --only/);
});

test("a pattern may be written as the spec's file", () => {
  for (const pattern of [
    "friend-dm.e2e.ts",
    "peers/friend-dm.e2e.ts",
    "e2e/app/specs/peers/friend-dm.e2e.ts",
    "./e2e/app/specs/peers/friend-dm.e2e.ts",
  ])
    assert.deepEqual(
      select("peers", peers, parseArgs(["peers", "--spec", pattern])),
      ["peers/friend-dm.e2e.ts"],
      pattern
    );
});

test("a run that would cover nothing is refused before it starts", () => {
  const found = new Map([["peers", peers]]);
  assert.throws(() => plan(parseArgs(["peers", "--spec", "friend"]), found), /matches no spec/);
  assert.throws(
    () => plan(parseArgs(["peers", "--spec", "friend-dm", "--spec", "nothing-*"]), found),
    /--spec nothing-\* matches no spec/
  );
  assert.throws(() => plan(parseArgs(["peers"]), new Map([["peers", []]])), /no spec is selected/);
});

test("a set refuses a config it doesn't list", () => {
  assert.throws(
    () => select("native", ["native/a.e2e.ts"], parseArgs(["native", "--set", "network"])),
    /set network has no specs for native/
  );
});

test("the plan keeps the configs' order and each config's specs", () => {
  const found = new Map([
    ["peers", peers],
    ["budget", ["budget/route-paused.e2e.ts"]],
  ]);
  assert.deepEqual(
    plan(parseArgs(["budget", "peers", "--spec", "*-dm", "--spec", "route-*"]), found),
    [
      ["budget", ["budget/route-paused.e2e.ts"]],
      ["peers", ["peers/friend-dm.e2e.ts"]],
    ]
  );
});
