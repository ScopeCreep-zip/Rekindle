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
//   pnpm test:app:proof devices devices-peers the camera/microphone configs
//   pnpm test:app:proof --set network         the network proof's specs (proof-select.ts)
//   pnpm test:app:proof peers --spec friend-dm --spec 'group-*'   only the matching specs
//   REKINDLE_PROOF_BASELINE=<sha> pnpm test:app:proof   also says whether a new failure's spec changed since <sha>
//
// The summary is printed last as one `[proof] summary {json}` line and kept
// in e2e/app/out/proof/<run>/summary.json. Exit 0 unless a failure is new.
// An interrupt (SIGINT, SIGTERM or SIGHUP) stops the spec in flight with its app and
// fleet, and the summary of what finished is still written; the run then
// exits 130.

import { type ChildProcess, execFileSync, spawn, spawnSync } from "node:child_process";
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
import { configFile, parseArgs, plan } from "./proof-select.ts";

const APP = import.meta.dirname;
const ROOT = path.resolve(APP, "..", "..");
const WDIO = path.join(ROOT, "node_modules", ".bin", "wdio");

/** `wdio.<name>.conf.ts` (`solo` is wdio.conf.ts), or a config path as given. */
function configPath(name: string): string {
  if (name.endsWith(".ts")) return path.resolve(name);
  return path.join(APP, configFile(name));
}

/** The spec files a config runs, relative to the config, in name order. */
async function specsOf(config: string): Promise<string[]> {
  const mod = (await import(config)) as {
    config: { specs?: (string | string[])[]; exclude?: string[] };
  };
  const cwd = path.dirname(config);
  const globs = mod.config.specs ?? [];
  const files = globs.flatMap((glob) => {
    if (Array.isArray(glob))
      throw new Error(
        `${path.basename(config)} shares a worker across specs. Run it directly through WebdriverIO.`
      );
    return globSync(glob, { cwd });
  });
  const excluded = new Set((mod.config.exclude ?? []).flatMap((glob) => globSync(glob, { cwd })));
  return [...new Set(files)]
    .filter((file) => !excluded.has(file))
    .map((file) => path.resolve(cwd, file))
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

/** The wdio run in flight, and whether the proof run was told to stop. */
let running: ChildProcess | null = null;
let interrupted = false;

/** How long a stopped wdio run has to close its app and fleet before it is killed. */
const STOP_GRACE_MS = 15_000;

/**
 * Stop the spec in flight. wdio runs in its own process group (the app, its
 * helper and the fleet are its descendants), so the signal reaches all of
 * them; whatever is left after the grace period is killed.
 */
function interrupt(): void {
  if (interrupted) return;
  interrupted = true;
  const child = running;
  if (child?.pid === undefined) return;
  const group = -child.pid;
  console.log("[proof] interrupted: stopping the spec in flight");
  try {
    process.kill(group, "SIGTERM");
  } catch {
    return;
  }
  setTimeout(() => {
    try {
      process.kill(group, "SIGKILL");
    } catch {
      // The group already ended.
    }
  }, STOP_GRACE_MS).unref();
}

/** One `wdio run`, in its own process group; the exit code, or the signal's name. */
function wdio(args: string[], env: NodeJS.ProcessEnv): Promise<number | string> {
  return new Promise((resolve) => {
    const child = spawn(WDIO, args, { cwd: ROOT, stdio: "inherit", env, detached: true });
    running = child;
    child.on("error", (e) => {
      running = null;
      resolve(String(e));
    });
    child.on("exit", (code, signal) => {
      running = null;
      resolve(code ?? signal ?? "unknown");
    });
  });
}

/** Run one spec file once under `config`, as attempt `n` (0 the first run). */
async function attempt(config: string, spec: string, n: number, out: string): Promise<Attempt> {
  const name = specName(spec);
  const stem = name.replace(/\.e2e\.ts$/, "").replace(/\//g, "-");
  const results = path.join(out, `${stem}.try-${n}.jsonl`);
  console.log(`[proof] ${name} ${n === 0 ? "run" : `rerun ${n} of ${RERUNS}`}`);
  const status = await wdio(["run", config, "--spec", spec], {
    ...process.env,
    REKINDLE_APP_RUN: runName(),
    REKINDLE_APP_ATTEMPT: `${stem}/try-${n}`,
    REKINDLE_APP_RESULTS: results,
    ...(built ? { REKINDLE_APP_NO_BUILD: "1" } : {}),
  });
  // The first run that got as far as a test built the app (launcher.ts
  // onPrepare); the rest reuse it. A run with no test recorded may be a
  // failed build, so the next one builds again.
  if (existsSync(results)) built = true;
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
  const passed = status === 0 && failures.length === 0;
  if (!passed && failures.length === 0)
    failures.push({
      spec: name,
      test: "(spec run)",
      error: `wdio exited ${status} with no failed test recorded`,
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
  /** Whether the run was stopped before every selected spec had run. */
  interrupted: boolean;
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
  /** A new failure whose reruns the interrupt cut short: failed, with no verdict yet. */
  unfinished: { spec: string; reruns: boolean[]; failures: Failure[] }[];
}

/**
 * Run one spec and file it in `summary` by the rule: passed, known (not
 * rerun), or new, which reruns it `RERUNS` times at once. A spec or a rerun
 * the interrupt cut short is left out: it has no verdict.
 */
async function runSpec(
  config: string,
  spec: string,
  out: string,
  registry: KnownEntry[],
  summary: Summary
): Promise<void> {
  const name = specName(spec);
  const first = await attempt(config, spec, 0, out);
  if (interrupted) return;
  if (first.passed) {
    summary.passed.push(name);
    return;
  }
  const verdict = classify(first.failures, registry, process.platform);
  if (verdict.kind === "known") {
    const entries = verdict.entries.map((e) => ({
      id: e.id,
      owner: e.owner,
      confirmed: e.confirmed,
    }));
    console.log(
      `[proof] ${name}: known (${entries.map((e) => `${e.id}, owner ${e.owner}`).join("; ")}); not rerun`
    );
    summary.known.push({ spec: name, entries, failures: first.failures });
    return;
  }
  const changed = changedSince(spec);
  const passes: boolean[] = [];
  for (let n = 1; n <= RERUNS && !interrupted; n++) {
    const rerun = await attempt(config, spec, n, out);
    // A rerun the interrupt cut short has no result.
    if (!interrupted) passes.push(rerun.passed);
  }
  if (interrupted) {
    // The first failure is still reported, with the reruns that finished.
    summary.unfinished.push({ spec: name, reruns: passes, failures: first.failures });
    return;
  }
  const outcome = rerunVerdict(passes);
  console.log(
    `[proof] ${name}: ${outcome} (reruns ${passes.map((p) => (p ? "pass" : "fail")).join(", ")})`
  );
  const row = { spec: name, changedSinceBaseline: changed, failures: first.failures };
  (outcome === "new: repeated" ? summary.newRepeated : summary.newIntermittent).push(row);
}

async function main(): Promise<void> {
  // Plan every config before starting a worker or creating its evidence.
  const selection = parseArgs(process.argv.slice(2));
  const files = new Map<string, string[]>();
  for (const name of selection.configs) files.set(name, await specsOf(configPath(name)));
  const names = new Map([...files].map(([name, found]) => [name, found.map(specName)]));
  const planned = plan(selection, names);
  const registry: KnownEntry[] = loadRegistry();
  const run = runName();
  const out = path.join(APP, "out", "proof", run);
  mkdirSync(out, { recursive: true });
  const summary: Summary = {
    run,
    interrupted: false,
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
    unfinished: [],
  };
  // wdio runs in its own session, so a closed terminal has to be passed on too.
  for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"] as const) process.on(signal, interrupt);
  configs: for (const [name, specs] of planned) {
    const found = files.get(name) ?? [];
    for (const wanted of specs) {
      if (interrupted) break configs;
      const spec = found.find((f) => specName(f) === wanted);
      if (spec !== undefined) await runSpec(configPath(name), spec, out, registry, summary);
    }
  }
  summary.interrupted = interrupted;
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
  for (const r of summary.unfinished)
    console.log(
      `[proof]   new, reruns cut short ${r.spec}: ${r.failures.map((f) => `${f.test}: ${f.error.split("\n")[0]}`).join(" | ")}`
    );
  if (interrupted)
    console.log("[proof] interrupted: the summary covers only the specs that finished");
  console.log(`[proof] summary ${JSON.stringify(summary)}`);
  if (interrupted) process.exitCode = 130;
  else process.exitCode = count.newRepeated + count.newIntermittent > 0 ? 1 : 0;
}

try {
  await main();
} catch (e) {
  // A mistake in the command (an unknown set, a pattern that names no spec)
  // is one line, not a stack trace.
  console.error(`[proof] refused: ${e instanceof Error ? e.message : String(e)}`);
  process.exitCode = 2;
}
