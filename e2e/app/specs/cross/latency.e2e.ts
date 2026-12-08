// The run's delivery verdict (cross-latency.ts): every hop judged on the
// way, each over its deadline recorded so the run could still collect the
// rest; here any breach fails the run, listed hop by hop.

import { expect } from "@wdio/globals";
import { step } from "../../cross.ts";
import { latencyBreaches } from "../../cross-latency.ts";

describe("cross-device delivery deadlines", () => {
  step("latency-verdict", async () => {
    expect(latencyBreaches()).toEqual([]);
    return "every judged hop landed within its deadline";
  });
});
