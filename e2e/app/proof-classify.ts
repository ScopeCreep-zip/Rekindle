// Plan E7.14 "Proof-run protocol" (4): a proof's failures are classified by
// a rule written down before the run, never case by case. The rule's data is
// the registry beside the specs (known-intermittent.json): one entry per
// known failure, with the case it fails in, the failure's own text as a
// signature, its cause and the plan step or branch that owns the fix
// (Chromium keeps a tracking bug per expectation; Mozilla a single tracking
// bug per intermittent test). This module is the rule itself, pure, so the
// runner (proof-run.ts) and the unit tests (scripts/tests/proof-classify.mjs)
// apply the same one. `cargo xtask check` keeps the registry from rotting
// (xtask/src/known_intermittent.rs).

import { readFileSync } from "node:fs";
import path from "node:path";

/** The platforms an entry was seen on (`process.platform`'s names). */
type Platform = "linux" | "darwin" | "both";

/** One known failure, as the registry writes it. */
export interface KnownEntry {
  /** A short unique name, used in reports. */
  id: string;
  /** The spec file under e2e/app/specs, e.g. `peers/friend-dm.e2e.ts`. */
  spec: string;
  /** The failing case's title as it ran (`total-chaos: …` for one pack); `*` stands for any text the spec fills in. */
  test: string;
  /** A regular expression the failure's error text matches: the stable part of the real message. */
  signature: string;
  /** The cause, in one line. */
  cause: string;
  /** The plan step or branch that owns the fix. */
  owner: string;
  platform: Platform;
  /** How often it was seen, and on which head. */
  rate: string;
  /** Whether the spec's later failures in the same run follow from this one (and count under it). */
  cascade: boolean;
  /** Whether the cause is confirmed from the run's evidence; `false` until it is. */
  confirmed: boolean;
}

/** A failed test or hook, as base.conf.ts records it (proof-results.ts). */
export interface Failure {
  spec: string;
  test: string;
  error: string;
}

/** The registry beside the specs. */
const REGISTRY = path.join(import.meta.dirname, "known-intermittent.json");

const FIELDS = [
  "id",
  "spec",
  "test",
  "signature",
  "cause",
  "owner",
  "platform",
  "rate",
  "cascade",
  "confirmed",
] as const;

/** Read and check the registry: every field present, ids unique, signatures valid expressions. */
export function loadRegistry(file = REGISTRY): KnownEntry[] {
  const raw = JSON.parse(readFileSync(file, "utf8")) as { entries?: unknown };
  if (!Array.isArray(raw.entries)) throw new Error(`${file}: no "entries" list`);
  const seen = new Set<string>();
  return raw.entries.map((e: Record<string, unknown>, i: number) => {
    for (const field of FIELDS) {
      if (!(field in e)) throw new Error(`${file}: entry ${i} has no "${field}"`);
    }
    const entry = e as unknown as KnownEntry;
    if (seen.has(entry.id)) throw new Error(`${file}: entry id "${entry.id}" is used twice`);
    seen.add(entry.id);
    if (!["linux", "darwin", "both"].includes(entry.platform))
      throw new Error(`${file}: ${entry.id}: platform "${entry.platform}"`);
    new RegExp(entry.signature, "m");
    return entry;
  });
}

/** `title` as the anchored expression its `*` parts allow. */
function titlePattern(title: string): RegExp {
  const parts = title.split("*").map((p) => p.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
  return new RegExp(`^${parts.join(".+")}$`);
}

/** Whether `entry` names `failure`: the same spec and case, its signature in the error, on this platform. */
export function matches(entry: KnownEntry, failure: Failure, platform: string): boolean {
  if (entry.platform !== "both" && entry.platform !== platform) return false;
  if (entry.spec !== failure.spec) return false;
  if (!titlePattern(entry.test).test(failure.test)) return false;
  return new RegExp(entry.signature, "m").test(failure.error);
}

/** A failed spec run, classified: every failure known (by these entries), or the failures no entry names. */
export type Verdict =
  | { kind: "known"; entries: KnownEntry[] }
  | { kind: "new"; unmatched: Failure[] };

/**
 * The rule: each failure, in the order the run hit them, must match an entry;
 * after a match of a `cascade` entry, the spec's later failures follow from
 * it. A run that failed with no failure recorded (the worker died before a
 * test) is new. Any failure no entry names makes the run new.
 */
export function classify(failures: Failure[], entries: KnownEntry[], platform: string): Verdict {
  if (failures.length === 0) return { kind: "new", unmatched: [] };
  const used: KnownEntry[] = [];
  const unmatched: Failure[] = [];
  for (const failure of failures) {
    const cascading = used.find((e) => e.cascade);
    if (cascading) continue;
    const entry = entries.find((e) => matches(e, failure, platform));
    if (!entry) unmatched.push(failure);
    else if (!used.includes(entry)) used.push(entry);
  }
  return unmatched.length === 0 ? { kind: "known", entries: used } : { kind: "new", unmatched };
}

/** How a new failure's three in-place reruns came out. */
export type RerunVerdict = "new: repeated" | "new: intermittent 3/3 pass";

/** GitHub's rule after Google's: any rerun that fails again blocks; three passes make it a new intermittent. */
export function rerunVerdict(passes: boolean[]): RerunVerdict {
  return passes.length > 0 && passes.every(Boolean)
    ? "new: intermittent 3/3 pass"
    : "new: repeated";
}

/** How many times the runner reruns a new failure in place. */
export const RERUNS = 3;
