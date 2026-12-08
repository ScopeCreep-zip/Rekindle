import { config as cross } from "./wdio.cross.conf.ts";

export const config: WebdriverIO.Config = {
  ...cross,
  specs: [
    // One worker keeps the fresh friendship available for the 1:1 voice calls.
    ["./specs/cross/friends.e2e.ts", "./specs/cross/call.e2e.ts", "./specs/cross/latency.e2e.ts"],
    // Then, with fresh identities: a community voice channel and Bob's webcam.
    "./specs/cross-devices/call.e2e.ts",
  ],
};
