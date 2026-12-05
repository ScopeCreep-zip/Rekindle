// What a skin switch did to a window's size, read from the Host's own trace
// (`src-tauri` `windows/shape/sizing.rs` `apply_switch` and `report`; the
// log is the app's, `host_log.ts`). ADR 0024: a switch asks for the pack's
// default size wherever the client chooses its size, reads the allocation
// back, and the skin lays as the actual size asks. On a Wayland compositor
// that marks floating windows tiled (COSMIC's default), GTK 3 keeps the
// window's size (`gdkwindow-wayland.c` `should_use_fixed_size`), so the
// read-back says the window kept it; the spec asserts each outcome's rule.

import { readFileSync } from "node:fs";
import { WAIT_MS, waitUntil } from "../walk/helpers.ts";
import { appLogPath } from "./host_log.ts";

const REQUEST = "skin switch: window size request";
const TOOK = "skin switch: the window took its new size";
const KEPT = "skin switch: the window kept its size";

/** What a switch did: asked for the size and the window took it or kept its own, or asked nothing (the window manager imposes it, or the window is already there). */
export type SwitchOutcome = "sized" | "kept" | "not-requested";

/** The window `label`'s switch lines in this run's app log so far: the
 *  Tauri label the Host logs, which is the window's WebDriver handle. */
function lines(label: string): string[] {
  return readFileSync(appLogPath(), "utf8")
    .split("\n")
    .filter((l) => l.includes("skin switch:") && l.includes(`window="${label}"`));
}

/** A mark before a switch: how many of `label`'s switch lines the log holds. */
export function switchMark(label: string): number {
  return lines(label).length;
}

/**
 * The outcome of the window `label`'s first switch after `mark`: its request
 * line, then, for a request, the read-back's took or kept line (the Host
 * reads it back within 3 s). Fails when the log holds no such line in time.
 */
export async function switchOutcome(label: string, mark: number): Promise<SwitchOutcome> {
  let outcome: SwitchOutcome | undefined;
  let seen: string[] = [];
  await waitUntil(
    async () => {
      seen = lines(label).slice(mark);
      const request = seen.findIndex((l) => l.includes(REQUEST));
      if (request < 0) return false;
      if (!seen[request]?.includes("outcome=Requested")) {
        outcome = "not-requested";
        return true;
      }
      const back = seen.slice(request + 1).find((l) => l.includes(TOOK) || l.includes(KEPT));
      if (!back) return false;
      outcome = back.includes(TOOK) ? "sized" : "kept";
      return true;
    },
    WAIT_MS,
    `${label}: the switch logged no size request and read-back`
  ).catch((e: unknown) => {
    const tail = seen.slice(-3).join(" | ");
    throw new Error(`${e instanceof Error ? e.message : String(e)}; lines: ${tail || "none"}`);
  });
  if (!outcome) throw new Error(`${label}: no switch outcome`);
  return outcome;
}
