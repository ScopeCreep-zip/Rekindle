import { base } from "./base.conf.ts";
import { crossBatonTimeout } from "./cross-env.ts";
import { APP_CAPABILITY, type AppCapability } from "./launcher.ts";

const batonTimeout = crossBatonTimeout();

export const config: WebdriverIO.Config = {
  ...base,
  // A nested spec list keeps all six files in one worker, in this order.
  // The removal runs before the latency verdict, which fails on any
  // breach: with bail, a verdict ahead of it would skip it.
  specs: [
    [
      "./specs/cross/friends.e2e.ts",
      "./specs/cross/direct-messages.e2e.ts",
      "./specs/cross/community.e2e.ts",
      "./specs/cross/group.e2e.ts",
      "./specs/cross/removal.e2e.ts",
      "./specs/cross/latency.e2e.ts",
    ],
  ],
  mochaOpts: { ...base.mochaOpts, bail: true, timeout: batonTimeout + 1_200_000 },
  // The run's end, after a bail too (cross-end.ts). Imported here, in the
  // worker, not at the top: the launcher loads this file as well.
  async after(_result: number, _capabilities: unknown, specs: string[]) {
    const { endCrossRun } = await import("./cross-end.ts");
    await endCrossRun(specs);
  },
  capabilities: [
    {
      // X11 on Linux, as the device specs run: a Wayland compositor gives a
      // window the test opens no system focus, and the direct chats send
      // read receipts only from a focused window. On macOS the launcher
      // hands the app the front (`foreground`).
      [APP_CAPABILITY]: {
        window: "login",
        display: "x11",
        foreground: true,
      } satisfies AppCapability,
    } as WebdriverIO.Capabilities,
  ],
};
