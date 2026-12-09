import assert from "node:assert/strict";
import { test } from "node:test";
import { setImmediate } from "node:timers/promises";
import { hostLobby, mountLobbyRoute, peerKey } from "./fixtures/window-routes.mjs";

test("the group lobby renders Host events across write acknowledgements", {
  timeout: 10_000,
}, async (t) => {
  const route = await mountLobbyRoute(t);
  const { document } = route;
  await route.subscribed;
  await setImmediate();
  const readsBeforeLive = route.snapshotReads();
  route.markLive();
  await route.snapshotRequested;

  document.querySelector(".game-lobby button").click();
  await route.hosted;
  route.emitLobby(hostLobby);
  await setImmediate();
  const title = document.querySelector(".game-lobby-title");
  assert.match(title?.textContent ?? "", /Dev Probe Game.*hosted by You/);

  route.acknowledgeHost();
  await setImmediate();
  assert.equal(document.querySelector(".game-lobby-error")?.textContent, undefined);
  assert.equal(document.querySelector(".game-lobby-title"), title);

  route.finishSnapshot(null);
  await setImmediate();
  assert.equal(document.querySelector(".game-lobby-title"), title);
  const members = () =>
    [...document.querySelectorAll(".game-lobby-member")].map((row) => row.textContent);
  assert.deepEqual(members(), ["You"]);

  route.emitLobby(null, "another-group");
  assert.equal(document.querySelector(".game-lobby-title"), title);
  route.emitLobby({ ...hostLobby, members: [peerKey], launch: { allowed: true } });
  assert.deepEqual(members(), ["You", "Dev Probe Friend"]);
  const launch = [...document.querySelectorAll(".game-lobby-actions button")].find(
    (button) => button.textContent === "Launch"
  );
  assert.equal(launch.getAttribute("aria-disabled"), null);
  assert.equal(readsBeforeLive, 0, "the lobby snapshot waits for the live stream");
  assert.equal(route.snapshotReads(), 1);
});
