// A review that hasn't shown when resolveIntent's window closes is left for
// the caller's next wait (e2e/walk/helpers.ts). These pin what that wait
// does when the review can no longer show, with a stand-in for the driver.

import assert from "node:assert/strict";
import { test } from "node:test";
import { forgetLateReviews, resolveIntent, waitUntil } from "../../e2e/walk/helpers.ts";

/** A driver whose one window shows no review; `open` and `readable` can be turned off. */
function driver() {
  const state = { open: true, readable: true, lookups: 0 };
  return {
    state,
    // The real driver keeps naming a closed window as the current one.
    getWindowHandle: async () => "chat-1",
    getWindowHandles: async () => (state.open ? ["buddy", "chat-1"] : ["buddy"]),
    $: async () => {
      state.lookups += 1;
      if (!state.open) throw new Error("no such window");
      if (!state.readable) throw new Error("the window could not be read");
      return {
        waitForDisplayed: async () => {
          throw new Error("not displayed");
        },
        isDisplayed: async () => false,
      };
    },
  };
}

test("a wait after the review's window closed goes on to its own condition", async () => {
  forgetLateReviews();
  const b = driver();
  assert.equal(await resolveIntent(b, { passphrase: "x", appearMs: 0 }), "none");
  b.state.open = false;
  const before = b.state.lookups;
  await waitUntil(async () => true, 1000, "the wait's own condition");
  assert.equal(b.state.lookups, before, "nothing is looked up in a closed window");
});

test("a review whose window closed is dropped, not asked about on every poll", async () => {
  forgetLateReviews();
  const b = driver();
  await resolveIntent(b, { passphrase: "x", appearMs: 0 });
  b.state.open = false;
  let polls = 0;
  let asked = 0;
  const handles = b.getWindowHandles;
  b.getWindowHandles = async () => {
    asked += 1;
    return handles();
  };
  await waitUntil(async () => ++polls >= 3, 5000, "three polls");
  assert.equal(asked, 1);
});

test("a window that can't be read shows no review, and the wait goes on", async () => {
  forgetLateReviews();
  const b = driver();
  await resolveIntent(b, { passphrase: "x", appearMs: 0 });
  b.state.readable = false;
  await waitUntil(async () => true, 1000, "the wait's own condition");
});
