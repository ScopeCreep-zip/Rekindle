import { config as cross } from "./wdio.cross.conf.ts";

export const config: WebdriverIO.Config = {
  ...cross,
  specs: ["./specs/cross-devices/call.e2e.ts"],
};
