// The run's delivery verdict (cross-latency.ts): every hop judged on the
// way, each over its deadline recorded so the run could still collect the
// rest; here any breach fails the run, listed hop by hop.

// The run's end (Bob reporting it, Alice waiting for it) is the worker's
// `after` hook (cross-end.ts), which runs after a bail too.

import { expect } from "@wdio/globals";
import { batonTimeout, step } from "../../cross.ts";
import { latencyBreaches } from "../../cross-latency.ts";

describe("cross-device delivery deadlines", function () {
  this.timeout(batonTimeout + 60_000);

  step("latency-verdict", async () => {
    expect(latencyBreaches()).toEqual([]);
    return "every judged hop landed within its deadline";
  });
});
