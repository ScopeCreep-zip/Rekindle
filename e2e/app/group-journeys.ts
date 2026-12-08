import { expect } from "@wdio/globals";
import type { Browser } from "webdriverio";
import { gone, NET_WAIT_MS, resolveIntent, shown, waitUntil } from "../walk/helpers.ts";
import type { User } from "./journeys.ts";

export async function appRoster(app: Browser, group: string, labels: string[]): Promise<void> {
  const expected = [...labels].sort();
  await waitUntil(
    async () => {
      const items = await app.$$(`ul[aria-label="Members of ${group}"] > li`);
      const actual = (await items.map((item) => item.getText())).sort();
      return (
        actual.length === expected.length &&
        actual.every((label, index) => label === expected[index])
      );
    },
    NET_WAIT_MS * 2,
    `${group} never displayed the roster ${labels.join(", ")}`
  );
}

export async function inviteGroupMember(app: Browser, user: User, member: string): Promise<void> {
  const invite = await shown(app, '//button[normalize-space(.)="Invite…"]');
  expect(await invite.getAttribute("aria-disabled")).toBeNull();
  await invite.click();
  const picker = `[role="dialog"] fieldset[aria-label="Friends to invite"]`;
  const checkbox = await shown(
    app,
    `//fieldset[@aria-label="Friends to invite"]//label[span[normalize-space(.)="${member}"]]/input[@type="checkbox"]`,
    NET_WAIT_MS
  );
  await checkbox.waitForEnabled({
    timeout: NET_WAIT_MS,
    timeoutMsg: `${member} never became eligible for a group invite`,
  });
  await checkbox.click();
  await (await shown(app, '[role="dialog"] button[type="submit"]')).click();
  expect(await resolveIntent(app, { passphrase: user.passphrase, appearMs: NET_WAIT_MS })).toBe(
    "committed"
  );
  await gone(app, picker, NET_WAIT_MS);
}
