import assert from "node:assert/strict";
import { test } from "node:test";
import { packPopups } from "../../e2e/app/skin-pack.ts";

test("opening Alloy's buddy InfoView leaves both conversation InfoViews to verify", () => {
  const declarations = packPopups("alloy");
  const opened = new Set(["buddy-list:Infoskin"]);
  assert.equal(declarations.get("buddy-list:Infoskin"), true);
  assert.deepEqual(
    [...declarations].filter(([owner, info]) => info && !opened.has(owner)),
    [["chat:Infoskin", true], ["group-chat:Infoskin", true]]
  );
});
