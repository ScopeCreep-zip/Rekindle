// `pnpm cross:verdict <run>...`: the pair's verdict is in, so the named
// cross-device run folders (e2e/app/out/keep/<run>/) lose their pin and are
// pruned like any other run (keep.ts PAIR_PENDING, defect 119). `--list`
// names the runs still pinned.

import { existsSync, readdirSync, rmSync } from "node:fs";
import path from "node:path";
import { PAIR_PENDING } from "./keep.ts";

const KEEP = path.join(import.meta.dirname, "out", "keep");

function pinned(): string[] {
  if (!existsSync(KEEP)) return [];
  return readdirSync(KEEP)
    .filter((name) => existsSync(path.join(KEEP, name, PAIR_PENDING)))
    .sort();
}

const runs = process.argv.slice(2);
if (runs.length === 0 || runs[0] === "--list") {
  for (const run of pinned()) console.log(run);
} else {
  for (const run of runs) {
    const pin = path.join(KEEP, path.basename(run), PAIR_PENDING);
    if (!existsSync(pin)) throw new Error(`${run} is not a pinned run under ${KEEP}`);
    rmSync(pin);
    console.log(`[cross-verdict] ${path.basename(run)} unpinned`);
  }
}
