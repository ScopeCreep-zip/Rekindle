// Plan E7.14 "Proof-run protocol" (4): each test's and failed hook's result,
// written by the worker (base.conf.ts afterTest/afterHook) as one JSON line
// to the file proof-run.ts names in REKINDLE_APP_RESULTS, so the runner
// classifies the run from the failures' own text (proof-classify.ts). A
// plain `wdio run` names no file and nothing is written.

import { appendFileSync } from "node:fs";
import path from "node:path";

const RESULTS_ENV = "REKINDLE_APP_RESULTS";
const SPECS = path.join(import.meta.dirname, "specs");
/** An ANSI colour code (ESC, `[`, digits and `;`, `m`): expect's diffs carry them under a colour terminal. */
const ANSI_COLOUR = new RegExp(`${String.fromCharCode(27)}\\[[0-9;]*m`, "g");

/** One recorded result: the spec under e2e/app/specs, the case or hook, and the error's text when it failed. */
export interface Recorded {
  spec: string;
  test: string;
  passed: boolean;
  error: string;
}

/** The error's text as the registry's signatures read it: message only, colour codes taken out. */
export function errorText(error: unknown): string {
  const text = error instanceof Error ? error.message : String(error ?? "");
  return text.replace(ANSI_COLOUR, "").slice(0, 4000);
}

/** Record one result, when a runner asked for them. */
export function recordResult(
  file: string | undefined,
  test: string,
  passed: boolean,
  error?: unknown
): void {
  const out = process.env[RESULTS_ENV];
  if (!out) return;
  const spec = file ? path.relative(SPECS, file).split(path.sep).join("/") : "unknown";
  const line: Recorded = { spec, test, passed, error: passed ? "" : errorText(error) };
  appendFileSync(out, `${JSON.stringify(line)}\n`);
}
