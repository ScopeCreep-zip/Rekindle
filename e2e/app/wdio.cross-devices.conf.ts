import { config as cross } from "./wdio.cross.conf.ts";

export const config: WebdriverIO.Config = {
  ...cross,
  // One worker keeps the fresh friendship available for the voice calls.
  specs: [
    ["./specs/cross/friends.e2e.ts", "./specs/cross/call.e2e.ts", "./specs/cross/latency.e2e.ts"],
  ],
};
