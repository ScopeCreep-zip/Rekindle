import assert from "node:assert/strict";
import { test } from "node:test";
import { settingsTabSelection } from "../../src/windows/settings_tab_selection.ts";

test("a delayed menu request cannot undo a newer local choice", async () => {
  const reply = Promise.withResolvers();
  const shown = [];
  const settings = settingsTabSelection(
    () => reply.promise,
    (choice) => shown.push(choice.tab)
  );

  const clicked = settings.choose("appearance");
  settings.receive({ tab: "profile", revision: 1 });
  assert.deepEqual(shown, ["appearance"]);

  reply.resolve({ tab: "appearance", revision: 3 });
  await clicked;
  settings.receive({ tab: "privacy", revision: 2 });
  assert.deepEqual(shown, ["appearance", "appearance"]);
});

test("a menu request made before subscribing is applied from the mount snapshot", async () => {
  const shown = [];
  const settings = settingsTabSelection(assert.fail, (choice) => shown.push(choice.tab));
  const read = async () => ({ tab: "privacy", revision: 4 });
  await settings.refresh(read);
  settings.receive({ tab: "audio", revision: 5 });
  await settings.refresh(read);
  assert.deepEqual(shown, ["privacy", "audio"]);
});

test("a newer menu request wins even if it arrives before the click reply", async () => {
  const reply = Promise.withResolvers();
  const shown = [];
  const settings = settingsTabSelection(
    () => reply.promise,
    (choice) => shown.push(choice.tab)
  );
  const clicked = settings.choose("appearance");

  settings.receive({ tab: "profile", revision: 2 });
  reply.resolve({ tab: "appearance", revision: 1 });
  await clicked;
  assert.deepEqual(shown, ["appearance", "profile"]);
});

test("rapid rail choices reach the Host in input order", async () => {
  const first = Promise.withResolvers();
  const sent = [];
  const shown = [];
  const settings = settingsTabSelection(
    (tab) => {
      sent.push(tab);
      return tab === "appearance" ? first.promise : Promise.resolve({ tab, revision: 2 });
    },
    (choice) => shown.push(choice.tab)
  );
  const clicked = settings.choose("appearance");
  const keyed = settings.choose("privacy");

  await Promise.resolve();
  assert.deepEqual(sent, ["appearance"]);
  assert.deepEqual(shown, ["appearance", "privacy"]);

  first.resolve({ tab: "appearance", revision: 1 });
  await Promise.all([clicked, keyed]);
  assert.deepEqual(sent, ["appearance", "privacy"]);
  assert.deepEqual(shown, ["appearance", "privacy", "privacy"]);
});
