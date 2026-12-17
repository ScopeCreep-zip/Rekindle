// The run's delivery verdict (cross-latency.ts): every hop judged on the
// way, each over its deadline recorded so the run could still collect the
// rest; here any breach fails the run, listed hop by hop.

import { expect } from "@wdio/globals";
import { awaitPeerFinished, BOB_DONE, batonTimeout, isAlice, publishBaton, step } from "../../cross.ts";
import { latencyBreaches } from "../../cross-latency.ts";

describe("cross-device delivery deadlines", function () {
  this.timeout(batonTimeout + 60_000);

  // The last spec: Alice's app stays up until Bob's run ends, passed or
  // failed, so nothing he still waits on (a receipt, a reply) loses its
  // sender mid-flight; Bob reports his end.
  after(async () => {
    if (isAlice) {
      console.log(`[cross] end: ${await awaitPeerFinished(BOB_DONE)}`);
    } else {
      publishBaton(BOB_DONE, "finished");
    }
  });

  step("latency-verdict", async () => {
    expect(latencyBreaches()).toEqual([]);
    return "every judged hop landed within its deadline";
  });
});
