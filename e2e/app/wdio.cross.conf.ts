import { base } from "./base.conf.ts";
import { crossEnvironment } from "./cross-env.ts";
import { APP_CAPABILITY, type AppCapability } from "./launcher.ts";

const { batonTimeout } = crossEnvironment();

export const config: WebdriverIO.Config = {
  ...base,
  // A nested spec list keeps all five files in one worker, in this order.
  specs: [
    [
      "./specs/cross/friends.e2e.ts",
      "./specs/cross/direct-messages.e2e.ts",
      "./specs/cross/community.e2e.ts",
      "./specs/cross/group.e2e.ts",
      "./specs/cross/latency.e2e.ts",
    ],
  ],
  mochaOpts: { ...base.mochaOpts, bail: true, timeout: batonTimeout + 1_200_000 },
  capabilities: [
    {
      [APP_CAPABILITY]: { window: "login", display: "native" } satisfies AppCapability,
    } as WebdriverIO.Capabilities,
  ],
};
