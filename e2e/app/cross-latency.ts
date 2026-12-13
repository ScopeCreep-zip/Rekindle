// How long each cross-device action takes to land on the other machine,
// against the project's delivery targets. A message carries its sender's
// send time (` t=<epoch ms>`); the receiver measures from it on its own
// clock. Both machines keep NTP time (checked 2026-12-05: Mac within 6 ms
// of time.apple.com, Linux 0.07 ms by chrony), so the two clocks compare
// directly within SKEW_MS.
//
// Targets: delivery 50-350 ms (docs/architecture/communities-overview.md:276),
// a 1:1 message over a live route 50-150 ms (docs/protocol/relay.md:113-115).
// Each deadline is the fail line, above the target: a 1:1 DmAck is delayed
// 2-10 s on purpose (D22, rekindle-dm ack.rs), and a send's measured time
// includes the sender's own intent dialog. A step over its deadline is a
// product defect: it is recorded, the run goes on to collect the rest, and
// the final verdict step (specs/cross/latency.e2e.ts) fails on any breach.

import { browser } from "@wdio/globals";
import { byText, NET_WAIT_MS } from "../walk/helpers.ts";

/** Waiting for the other machine's own UI steps, never the network. */
export const PEER_PACE_MS = NET_WAIT_MS;

export const DEADLINE_MS = {
  /** A friend request, from Bob's submit to Alice's pending list. */
  request: 15_000,
  /** A friend's presence, from the friendship to the row's Online. */
  presence: 10_000,
  /** A 1:1 message, from send to the peer's conversation. */
  dm: 5_000,
  /** A 1:1 Delivered, from send (DmAck delay 2-10 s, D22). */
  delivered: 15_000,
  /** A channel post or edit, from send to the peer's channel. */
  post: 10_000,
  /** A group message, from send to the other members. */
  group: 5_000,
} as const;

const TARGET_MS = 350;
export const SKEW_MS = 100;
// No boundary after the digits: the driver reads an element's `textContent`,
// where a stamped body runs straight into what follows it (a pending
// request's "Accept"), and a stamp is always the first 13 digits.
const STAMP = / t=(\d{13})/;

/** `text` stamped with this machine's send time. */
export function stamped(text: string): string {
  return `${text} t=${Date.now()}`;
}

/** The send time a stamped body carries. */
function stampOf(body: string): number | undefined {
  const match = STAMP.exec(body);
  return match ? Number(match[1]) : undefined;
}

const breaches: string[] = [];

/** Every deadline this run missed. */
export function latencyBreaches(): readonly string[] {
  return breaches;
}

/**
 * Judge one hop: `sent` on the sender's clock, `seen` when this machine
 * first found it, `watching` since when this machine was looking. `seen -
 * sent` bounds the hop's latency from above. It is a breach only if this
 * machine was already looking before the deadline ran out; otherwise the
 * sample says nothing and is logged as such.
 */
function judge(
  name: string,
  times: { sent: number; watching: number; seen: number },
  deadline: number
): string {
  const took = times.seen - times.sent;
  const line = `${name} ${took}ms deadline=${deadline}ms target=${TARGET_MS}ms`;
  if (took <= deadline + SKEW_MS) {
    console.log(`[latency] ${line}`);
    return `landed in ${took} ms`;
  }
  if (times.watching > times.sent + deadline) {
    console.log(
      `[latency] ${name} unmeasured: watching began ${times.watching - times.sent} ms after the send`
    );
    return "arrived before this machine looked";
  }
  console.log(`[latency] ${line} BREACH`);
  breaches.push(line);
  return `landed in ${took} ms, over its ${deadline} ms deadline`;
}

/**
 * Wait for a stamped `text` in `selector` while the peer gets to its send,
 * then judge the hop from the stamp.
 */
export async function seeStamped(
  name: string,
  selector: string,
  text: string,
  deadline: number,
  pace = PEER_PACE_MS
): Promise<string> {
  const watching = Date.now();
  const element = await byText(browser, selector, text, pace);
  const seen = Date.now();
  const sent = stampOf(await element.getText());
  if (sent === undefined) throw new Error(`"${text}" arrived without its send time`);
  return judge(name, { sent, watching, seen }, deadline);
}

/** Judge a hop this machine timed itself, such as a receipt. */
export function judgeLocal(name: string, started: number, deadline: number): string {
  return judge(name, { sent: started, watching: started, seen: Date.now() }, deadline);
}

/**
 * A moment the other machine cannot see in a message (a deletion, a read):
 * the lead pairs the two machines' marks.
 */
export function mark(name: string): void {
  console.log(`[cross-mark] ${name} t=${new Date().toISOString()}`);
}
