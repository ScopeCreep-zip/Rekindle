import assert from "node:assert/strict";
import { test } from "node:test";
import * as probe from "./brand_probe.ts";

test("checks context-menu cascades and links with clean labels", () => {
  const shell = {
    root: [
      {
        id: "tools",
        menuNames: { tool: "Tools" },
        triggers: [{ on: { kind: "rightClick" }, run: { kind: "menu", arg: "tool" } }],
      },
    ],
    menus: {
      menus: [
        {
          menu: "tool",
          items: [
            {
              label: "Friends",
              items: [
                { label: "Xfire Accounts", run: { kind: "showSettings" } },
                {
                  label: "Help",
                  run: { kind: "launchUrl", arg: { url: "https://xfire.com/help" } },
                },
              ],
            },
          ],
        },
      ],
    },
  };
  assert.deepEqual(probe.skinActionFindings?.(shell), [
    "skin menu label contains the legacy product name",
    "skin link points to the legacy site",
  ]);
});
