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

const REQUEST = "Cross-device friend request";

describe("cross-device friends", () => {
  step("identity", async () => {
    await createIdentity(browser, user);
    return `created ${user.displayName}`;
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
      ).catch(() => {
        throw new Error(
          `No request arrived after publishing baton "${FRIEND_CODE}" (${batonTimeout} ms)`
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
