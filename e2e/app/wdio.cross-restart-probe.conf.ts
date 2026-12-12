// TEST-ONLY PROBE: the cross run's conf with only the restart probe spec.
// No bail: every restart runs and reports, so one lost receipt does not
// hide whether the later restarts' messages flow (each delivered-N step
// still fails the run on its exchange's Delivered miss).
import { config as cross } from "./wdio.cross.conf.ts";

export const config: WebdriverIO.Config = {
  ...cross,
  mochaOpts: { ...cross.mochaOpts, bail: false },
  specs: [["./specs/cross/restart-probe.e2e.ts"]],
};
