import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (name) =>
  readFileSync(new URL(`../../src/windows/chat_window/${name}.tsx`, import.meta.url), "utf8");

test("chat voice controls defer to the pack only for the same call action", () => {
  const direct = read("DirectChat");
  const group = read("GroupChat");
  assert.match(direct, /!skinAuthorsCall\("start"\)/);
  assert.match(direct, /skinAuthorsCall\(outgoingToThisPeer\(\) \? "cancel" : "end"\)/);
  assert.match(group, /!skinAuthorsGroupCall\(groupCallControl\(\)\)/);
  assert.match(group, /return "join"/);
  assert.match(group, /return "cancel"/);
  assert.match(group, /return "end"/);
});
