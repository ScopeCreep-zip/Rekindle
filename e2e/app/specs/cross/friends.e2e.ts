import { browser } from "@wdio/globals";
import { NET_WAIT_MS, waitUntil } from "../../../walk/helpers.ts";
import {
  batonTimeout,
  FRIEND_CODE,
  isAlice,
  peer,
  publishBaton,
  step,
  user,
  waitForBaton,
} from "../../cross.ts";
import { DEADLINE_MS, judgeLocal, seeStamped, stamped } from "../../cross-latency.ts";
import {
  acceptRequest,
  createIdentity,
  friendCode,
  friendRow,
  requestFriend,
} from "../../journeys.ts";
import { machineState } from "../../machine.ts";

const REQUEST = "Cross-device friend request";

describe("cross-device friends", () => {
  step("identity", async () => {
    await createIdentity(browser, user);
    return `created ${user.displayName}`;
  });

  // The direct chats send read receipts only from a window with system
  // focus, and no desktop lets a test take the front: macOS leaves an app
  // launched from a background session behind the one in use. A person
  // clicks the app once; the run waits for that here, before any hop is
  // timed, and says so, instead of timing out at the first DM step.
  step("foreground", async () => {
    const focused = () => browser.execute(() => document.hasFocus());
    if (await focused()) return "the app's window has focus";
    console.log(`[cross-attention] click the app's window on this machine ${machineState()}`);
    await waitUntil(focused, batonTimeout, "").catch(() => {
      throw new Error(
        `The app's window never took focus (waited ${batonTimeout} ms); click it once after launch. ${machineState()}`
      );
    });
    return "the app's window took focus after a click";
  });

  step("friend-code", async () => {
    if (isAlice) {
      publishBaton(FRIEND_CODE, await friendCode(browser));
      return "published Alice's friend code";
    }
    // The request carries Bob's send time; Alice judges its hop from it.
    await requestFriend(browser, user, await waitForBaton(FRIEND_CODE), stamped(REQUEST));
    return "sent Bob's request";
  });

  step("friend-accept", async () => {
    let landed = "";
    if (isAlice) {
      // While the agents carry the code (their hop is not the network's),
      // Alice waits in her own app for Bob's request.
      landed = await seeStamped(
        "friend-request",
        ".pending-item",
        REQUEST,
        DEADLINE_MS.request,
        batonTimeout
      ).catch((error: unknown) => {
        // The cause stays in the message: a request that arrived unreadable
        // is not a request that never arrived.
        const cause = error instanceof Error ? error.message : String(error);
        throw new Error(
          `No request judged after publishing baton "${FRIEND_CODE}" (waited up to ${batonTimeout} ms): ${cause}`
        );
      });
      await acceptRequest(browser, user, REQUEST);
    }
    await friendRow(browser, peer);
    return `listed ${peer} after Alice accepted the request${landed && `; the request ${landed}`}`;
  });

  step("friend-presence", async () => {
    const started = Date.now();
    await waitUntil(
      async () => {
        const row = await friendRow(browser, peer);
        return (
          (await (
            await row.$('[role="img"][aria-label^="Status:"]')
          ).getAttribute("aria-label")) === "Status: Online"
        );
      },
      NET_WAIT_MS,
      `${peer}'s friend row never showed Online`
    );
    return `saw ${peer} online, ${judgeLocal("friend-presence", started, DEADLINE_MS.presence)}`;
  });
});
