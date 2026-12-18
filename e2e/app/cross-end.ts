// The end of a cross-device run, from the worker's `after` hook
// (wdio.cross.conf.ts), which WebdriverIO runs once the worker's last spec
// ends, after a bail too: a spec's own `after` never runs once Mocha bails
// past its file, so Bob's end would never be reported.

import { awaitPeerFinished, BOB_DONE, isAlice, publishBaton } from "./cross.ts";
import { stopStartedPeers } from "./fleet.ts";

/** The worker that runs the latency verdict: the run's last stretch. */
const LAST_SPEC = "/specs/cross/latency.e2e.ts";

/**
 * In the worker whose specs end with the latency verdict: Bob reports his
 * run's end; Alice's app and her headless peers stay up until it, so
 * nothing either still waits on (a receipt, a key rotation) loses its
 * sender mid-flight. Other workers (wdio.cross-devices.conf.ts's second
 * part) end as before.
 */
export async function endCrossRun(specs: string[]): Promise<void> {
  if (!specs.some((spec) => spec.endsWith(LAST_SPEC))) return;
  if (!isAlice) {
    publishBaton(BOB_DONE, "finished");
    return;
  }
  console.log(`[cross] end: ${await awaitPeerFinished(BOB_DONE)}`);
  await stopStartedPeers();
}
