import assert from "node:assert/strict";
import { test } from "node:test";
import { splitTargets, targetRules } from "../../e2e/app/target_rules.ts";

// Onyx after lane 5: Main's caption buttons are served short, Chat's and
// Community's same-named buttons a full 24 px target.
const node = (id, rule) => ({ id, target: { rule } });
const shells = [
  {
    window: "main",
    root: [
      {
        id: "TitleBar",
        children: [node("Minimize", "short"), node("Maximize", "short"), node("Close", "short")],
      },
    ],
  },
  {
    window: "chat",
    root: [node("Minimize", "full"), node("Maximize", "full"), node("ChatClose", "full")],
  },
  {
    window: "community",
    root: [node("Minimize", "full"), node("Maximize", "full"), node("ChatClose", "full")],
  },
  { window: "main", popup: { name: "MainMenuPopup" }, root: [node("Maximize", "full")] },
];
const sels = ["#a", "#b", "#c"];
const ids = ["Minimize", "Maximize", "Close"];

test("a buddy list's short caption targets stay short beside other windows' same ids", () => {
  const split = splitTargets(sels, ids, [], targetRules(shells, { kind: "main" }));
  assert.deepEqual(split, { short: ["Close", "Maximize", "Minimize"], other: [] });
});

test("a community window's caption targets follow its own shell", () => {
  const split = splitTargets(sels, ids, [], targetRules(shells, { kind: "community" }));
  assert.deepEqual(split, { short: [], other: ["Close", "Maximize", "Minimize"] });
});

test("a popup document reads its popup's shell and a met target is no finding", () => {
  const rules = targetRules(shells, { kind: undefined, popup: "MainMenuPopup" });
  assert.equal(rules.get("Maximize"), "full");
  assert.equal(rules.get("Minimize"), undefined);
  assert.deepEqual(splitTargets(sels, ids, ["#b"], targetRules(shells, { kind: "main" })), {
    short: ["Close", "Minimize"],
    other: [],
  });
});
