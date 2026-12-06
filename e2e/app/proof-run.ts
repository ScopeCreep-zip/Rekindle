// Plan E7.14 "Proof-run protocol" (4) and (6), slice S-P3: a real-app proof
// run that classifies its own failures by the rule written down before it
// (proof-classify.ts over known-intermittent.json), never case by case.
//
// Each spec file runs as its own `wdio run <config> --spec <file>`, one after
// another on one build, so a new failure is rerun in place at once, on the
// machine state it failed on:
//   - a spec whose failures all match registry entries is "known": still red
//     in the report, listed with each entry's owner, and not rerun;
//   - a failure no entry names reruns that spec 3 times (GitHub's flaky-test
//     rule, after Google's definition: "a test that exhibits both a passing
//     and a failing result with the same code"). Any rerun that fails again
//     is "new: repeated" and blocks; three passes are "new: intermittent 3/3
//     pass", which needs a registry entry (cause and owner) before the proof
//     is signed.
// WebdriverIO's specFileRetries is not this: it reruns any failure and hides
// the first one (and WebdriverIO itself warns against raising reruns for
// unstable tests). Every attempt keeps its own evidence (keep.ts).
//
//   pnpm test:app:proof                       solo, peers, native, budget (pnpm test:app's configs)
//   pnpm test:app:proof devices devices-peers the cross-device configs
//   REKINDLE_PROOF_BASELINE=<sha> pnpm test:app:proof   also says whether a new failure's spec changed since <sha>
//
// The summary is printed last as one `[proof] summary {json}` line and kept
// in e2e/app/out/proof/<run>/summary.json. Exit 0 unless a failure is new.

import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, globSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { runName } from "./keep.ts";
import {
  classify,
  type Failure,
  type KnownEntry,
  loadRegistry,
  RERUNS,
  rerunVerdict,
} from "./proof-classify.ts";
import type { Recorded } from "./proof-results.ts";

const APP = import.meta.dirname;
const ROOT = path.resolve(APP, "..", "..");
const WDIO = path.join(ROOT, "node_modules", ".bin", "wdio");

/** pnpm test:app's configs, in its order. */
const DEFAULT_CONFIGS = ["conf", "peers", "native", "budget"];

/** `wdio.<name>.conf.ts` (`conf` is wdio.conf.ts), or a config path as given. */
function configPath(name: string): string {
  if (name.endsWith(".ts")) return path.resolve(name);
  return path.join(APP, name === "conf" ? "wdio.conf.ts" : `wdio.${name}.conf.ts`);
}

/** The spec files a config runs: its `specs` globs, relative to the config, in name order. */
async function specsOf(config: string): Promise<string[]> {
  const mod = (await import(config)) as { config: { specs?: string[] } };
  const globs = mod.config.specs ?? [];
  return globs
    .flatMap((g) =>
      globSync(g, { cwd: path.dirname(config) }).map((f) => path.resolve(path.dirname(config), f))
    )
    .sort();
}

/** A spec's name under e2e/app/specs, as the registry writes it. */
const specName = (file: string): string =>
  path.relative(path.join(APP, "specs"), file).split(path.sep).join("/");

interface Attempt {
  passed: boolean;
  failures: Failure[];
}

let built = process.env.REKINDLE_APP_NO_BUILD === "1";

/** Run one spec file once under `config`, as attempt `n` (0 the first run). */
function attempt(config: string, spec: string, n: number, out: string): Attempt {
  const name = specName(spec);
  const stem = name.replace(/\.e2e\.ts$/, "").replace(/\//g, "-");
  const results = path.join(out, `${stem}.try-${n}.jsonl`);
  console.log(`[proof] ${name} ${n === 0 ? "run" : `rerun ${n} of ${RERUNS}`}`);
  const run = spawnSync(WDIO, ["run", config, "--spec", spec], {
    cwd: ROOT,
    stdio: "inherit",
    env: {
      ...process.env,
      REKINDLE_APP_RUN: runName(),
      REKINDLE_APP_ATTEMPT: `${stem}/try-${n}`,
      REKINDLE_APP_RESULTS: results,
      ...(built ? { REKINDLE_APP_NO_BUILD: "1" } : {}),
    },
  });
  // The first run built the app (launcher.ts onPrepare); the rest reuse it.
  built = true;
  const recorded: Recorded[] = existsSync(results)
    ? readFileSync(results, "utf8")
        .split("\n")
        .filter(Boolean)
        .map((l) => JSON.parse(l) as Recorded)
    : [];
  // The spec is the one this attempt ran (a hook's record may not know its file).
  const failures = recorded
    .filter((r) => !r.passed)
    .map((r) => ({ spec: name, test: r.test, error: r.error }));
  const passed = run.status === 0 && failures.length === 0;
  if (!passed && failures.length === 0)
    failures.push({
      spec: name,
      test: "(spec run)",
      error: `wdio exited ${run.status ?? run.signal} with no failed test recorded`,
    });
  return { passed, failures };
}

/** Whether `spec` changed between the baseline and this head (plan (4): checked before a rerun). */
function changedSince(spec: string): boolean | null {
  const baseline = process.env.REKINDLE_PROOF_BASELINE;
  if (!baseline) return null;
  const diff = spawnSync("git", ["diff", "--quiet", baseline, "HEAD", "--", spec], { cwd: ROOT });
  return diff.status === 1;
}

interface Summary {
  run: string;
  head: string;
  baseline: string | null;
  platform: string;
  passed: string[];
  known: {
    spec: string;
    entries: { id: string; owner: string; confirmed: boolean }[];
    failures: Failure[];
  }[];
  newRepeated: { spec: string; changedSinceBaseline: boolean | null; failures: Failure[] }[];
  newIntermittent: { spec: string; changedSinceBaseline: boolean | null; failures: Failure[] }[];
}

async function main(): Promise<void> {
  const registry: KnownEntry[] = loadRegistry();
  const run = runName();
  const out = path.join(APP, "out", "proof", run);
  mkdirSync(out, { recursive: true });
  const summary: Summary = {
    run,
    head: execFileSync("git", ["rev-parse", "--short", "HEAD"], {
      cwd: ROOT,
      encoding: "utf8",
    }).trim(),
    baseline: process.env.REKINDLE_PROOF_BASELINE ?? null,
    platform: process.platform,
    passed: [],
    known: [],
    newRepeated: [],
    newIntermittent: [],
  };
  const configs = process.argv.slice(2);
  for (const name of configs.length > 0 ? configs : DEFAULT_CONFIGS) {
    const config = configPath(name);
    for (const spec of await specsOf(config)) {
      const first = attempt(config, spec, 0, out);
      if (first.passed) {
        summary.passed.push(specName(spec));
        continue;
      }
      const verdict = classify(first.failures, registry, process.platform);
      if (verdict.kind === "known") {
        const entries = verdict.entries.map((e) => ({
          id: e.id,
          owner: e.owner,
          confirmed: e.confirmed,
        }));
        console.log(
          `[proof] ${specName(spec)}: known (${entries.map((e) => `${e.id}, owner ${e.owner}`).join("; ")}); not rerun`
        );
        summary.known.push({ spec: specName(spec), entries, failures: first.failures });
        continue;
      }
      const changed = changedSince(spec);
      const passes: boolean[] = [];
      for (let n = 1; n <= RERUNS; n++) passes.push(attempt(config, spec, n, out).passed);
      const outcome = rerunVerdict(passes);
      console.log(
        `[proof] ${specName(spec)}: ${outcome} (reruns ${passes.map((p) => (p ? "pass" : "fail")).join(", ")})`
      );
      const row = { spec: specName(spec), changedSinceBaseline: changed, failures: first.failures };
      (outcome === "new: repeated" ? summary.newRepeated : summary.newIntermittent).push(row);
    }
  }
  writeFileSync(path.join(out, "summary.json"), `${JSON.stringify(summary, null, 2)}\n`);
  const count = {
    passed: summary.passed.length,
    known: summary.known.length,
    newRepeated: summary.newRepeated.length,
    newIntermittent: summary.newIntermittent.length,
  };
  console.log(
    `[proof] ${count.passed} passed, ${count.known} known, ${count.newRepeated} new: repeated, ${count.newIntermittent} new: intermittent 3/3 pass`
  );
  for (const k of summary.known)
    console.log(
      `[proof]   known ${k.spec}: ${k.entries.map((e) => `${e.id} (owner ${e.owner}${e.confirmed ? "" : ", cause unconfirmed"})`).join("; ")}`
    );
  for (const r of summary.newRepeated)
    console.log(
      `[proof]   new: repeated ${r.spec}: ${r.failures.map((f) => `${f.test}: ${f.error.split("\n")[0]}`).join(" | ")}`
    );
  for (const r of summary.newIntermittent)
    console.log(
      `[proof]   new: intermittent ${r.spec} (needs a registry entry): ${r.failures.map((f) => `${f.test}: ${f.error.split("\n")[0]}`).join(" | ")}`
    );
  console.log(`[proof] summary ${JSON.stringify(summary)}`);
  process.exitCode = count.newRepeated + count.newIntermittent > 0 ? 1 : 0;
}

await main();
