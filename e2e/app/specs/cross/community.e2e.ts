import { browser } from "@wdio/globals";
import {
  byText,
  NET_WAIT_MS,
  press,
  resolveIntent,
  shown,
  typeInto,
  waitUntil,
} from "../../../walk/helpers.ts";
import {
  batonTimeout,
  COMMUNITY_INVITE,
  isAlice,
  peer,
  publishBaton,
  sendSignal,
  step,
  user,
  waitForBaton,
  waitForSignal,
} from "../../cross.ts";
import { DEADLINE_MS, judgeLocal, mark, seeStamped, stamped } from "../../cross-latency.ts";
import {
  createCommunity,
  createInvite,
  joinCommunity,
  openCommunity,
  postMessage,
  selectChannel,
  setCommunityName,
} from "../../journeys.ts";

const COMMUNITY = "Cross-device Hall";
const CHANNEL = "general";
const MESSAGES = ".community-main .chat-message";
const EDITED = "Alice revised her cross-device post";
const post = (name: string): string => `Cross-device post from ${name}`;

async function postAction(text: string, label: "Edit message" | "Delete message"): Promise<void> {
  const row = await byText(browser, MESSAGES, text, NET_WAIT_MS);
  const button = await row.$(`[aria-label="${label}"]`);
  await button.waitForExist({ timeout: NET_WAIT_MS });
  await press(browser, button);
}

describe("cross-device community", () => {
  step("community-invite", async () => {
    if (isAlice) {
      await createCommunity(browser, user, COMMUNITY);
      await openCommunity(browser, COMMUNITY);
      publishBaton(COMMUNITY_INVITE, await createInvite(browser, user, 1));
      return "published the community invite";
    }
    await joinCommunity(browser, user, await waitForBaton(COMMUNITY_INVITE), COMMUNITY);
    return "joined Alice's community";
  });

  step("community-channel", async () => {
    await openCommunity(browser, COMMUNITY);
    await setCommunityName(browser, user, user.displayName);
    await selectChannel(browser, CHANNEL);
    return `opened #${CHANNEL} as ${user.displayName}`;
  });

  step("community-posts", async () => {
    await postMessage(browser, user, stamped(post(user.displayName)));
    // The invite reaches Bob through the agents (their hop is not the
    // network's), and he joins before he can post: Alice waits for his first
    // post as long as a baton may take, as she does for his friend request.
    const landed = await seeStamped(
      "community-post",
      MESSAGES,
      post(peer),
      DEADLINE_MS.post,
      isAlice ? batonTimeout : undefined
    );
    return `posted and saw ${peer}'s post, ${landed}`;
  });

  step("community-presence", async () => {
    const started = Date.now();
    await waitUntil(
      async () => {
        const name = await byText(browser, ".member-item .member-name", peer);
        return browser.execute(
          (node: HTMLElement) =>
            node
              .closest(".member-item")
              ?.querySelector('[role="img"]')
              ?.getAttribute("aria-label") === "Status: Online",
          name as unknown as HTMLElement
        );
      },
      NET_WAIT_MS,
      `${peer}'s community member row never showed Online`
    );
    const landed = judgeLocal("community-presence", started, DEADLINE_MS.presence);
    return `saw ${peer} online in the member list, ${landed}`;
  });

  step("channel-edit", async () => {
    // Bob confirms he saw the original before Alice can change it.
    if (isAlice) {
      await waitForSignal("channel original");
      await openCommunity(browser, COMMUNITY);
      await postAction(post(user.displayName), "Edit message");
      // The window's one composer: under a skin it sits in the tree's chat
      // slot, outside .community-main.
      const editor = await shown(browser, ".message-input-editing");
      await typeInto(editor, stamped(EDITED));
      await browser.keys("Enter");
      await resolveIntent(browser, { passphrase: user.passphrase, appearMs: 1500 });
    } else {
      await sendSignal("channel original");
      await openCommunity(browser, COMMUNITY);
    }
    // Bob judges the edit's hop from the send time the revision carries.
    const landed = isAlice
      ? "her own"
      : await seeStamped("channel-edit", MESSAGES, EDITED, DEADLINE_MS.post);
    const row = await byText(browser, MESSAGES, EDITED, NET_WAIT_MS);
    await (await row.$(".edit-indicator")).waitForDisplayed();
    return `saw Alice's revised channel message with its edited label (${landed})`;
  });

  step("channel-delete", async () => {
    if (isAlice) {
      await waitForSignal("channel edit seen");
      await openCommunity(browser, COMMUNITY);
      await postAction(EDITED, "Delete message");
      await resolveIntent(browser, { passphrase: user.passphrase, appearMs: 3000 });
      mark("channel-delete-sent");
    } else {
      await sendSignal("channel edit seen");
      await openCommunity(browser, COMMUNITY);
    }
    await waitUntil(
      async () =>
        !(await browser.execute(
          (selector, text) =>
            Array.from(document.querySelectorAll(selector)).some((row) =>
              row.textContent?.includes(text)
            ),
          MESSAGES,
          EDITED
        )),
      NET_WAIT_MS,
      "Alice's deleted channel message remained visible"
    );
    mark("channel-delete-seen");
    return "saw Alice's edited post disappear after deletion";
  });

  step("community-complete", async () => {
    if (isAlice) await waitForSignal("channel deletion seen");
    else await sendSignal("channel deletion seen");
    return "confirmed Bob saw the channel deletion";
  });
});
