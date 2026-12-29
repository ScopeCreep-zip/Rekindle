/**
 * The node's time in this window. The node owns the time: every date, age
 * and countdown is counted from here, never from the webview's clock
 * (`cargo xtask check-wall-clock` refuses `Date.now()`).
 *
 * The window holds the newest time the node sent and how long ago it came,
 * measured on the webview's monotonic clock, as `NodeTime` does for a client
 * of the IPC bus (`crates/rekindle-ipc/src/message.rs`).
 */

import { invoke } from "./invoke";

/** `rekindle_ipc::Timestamp`. */
export interface NodeTimestamp {
  /** The run of the node this was given out in. */
  epoch: number;
  /** Milliseconds since that run began: which of two is newer. */
  monotonicMs: number;
  /** Milliseconds since the Unix epoch. */
  wallMs: number;
}

let newest: { sent: NodeTimestamp; arrivedAt: number } | null = null;

/** Whether `a` was given out before `b`: by the run, then within it. */
function isOlder(a: NodeTimestamp, b: NodeTimestamp): boolean {
  return a.epoch === b.epoch ? a.monotonicMs < b.monotonicMs : a.epoch < b.epoch;
}

/** Take in a time the node sent. The answer to `node_time` and the event
 *  stream arrive apart, so one older than what is held changes nothing. */
export function observeNodeTime(sent: NodeTimestamp): void {
  if (newest !== null && isOlder(sent, newest.sent)) return;
  newest = { sent, arrivedAt: performance.now() };
}

/** Ask the node. `main.tsx` waits for this before it renders anything. */
export async function syncNodeTime(): Promise<void> {
  observeNodeTime(await invoke<NodeTimestamp>("node_time"));
}

/** The node's time now, in epoch milliseconds. */
export function nodeNowMs(): number {
  if (newest === null) throw new Error("nodeNowMs() was read before syncNodeTime() answered");
  return Math.round(newest.sent.wallMs + performance.now() - newest.arrivedAt);
}

/** [`nodeNowMs`] in whole seconds. */
export function nodeNowSecs(): number {
  return Math.floor(nodeNowMs() / 1000);
}

/** Ask again whenever the window is shown: a webview's monotonic clock may
 *  stop while the machine sleeps. */
export function resyncNodeTimeWhenShown(): void {
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState !== "visible") return;
    syncNodeTime().catch((err) => console.error("node_time failed", err));
  });
}
