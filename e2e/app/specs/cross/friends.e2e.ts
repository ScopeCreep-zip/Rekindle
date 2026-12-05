import { browser } from "@wdio/globals";
import { byText, NET_WAIT_MS, waitUntil } from "../../../walk/helpers.ts";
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
    await requestFriend(browser, user, await waitForBaton(FRIEND_CODE), REQUEST);
    return "sent Bob's request";
  });

  step("friend-accept", async () => {
    if (isAlice) {
      // While the agents carry the code, Alice waits in her own app for Bob.
      await byText(browser, ".pending-item", REQUEST, batonTimeout).catch(() => {
        throw new Error(
          `No request arrived after publishing baton "${FRIEND_CODE}" (${batonTimeout} ms)`
        );
      });
      await acceptRequest(browser, user, REQUEST);
    }
    await friendRow(browser, peer);
    return `listed ${peer} after Alice accepted the request`;
  });

  step("friend-presence", async () => {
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
    return `saw ${peer} online`;
  });
});
