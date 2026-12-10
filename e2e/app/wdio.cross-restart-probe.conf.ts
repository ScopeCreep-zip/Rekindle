// TEST-ONLY PROBE: the cross run's conf with only the restart probe spec.
import { config as cross } from "./wdio.cross.conf.ts";

export const config: WebdriverIO.Config = {
  ...cross,
  specs: [["./specs/cross/restart-probe.e2e.ts"]],
};
