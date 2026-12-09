import { browser, expect } from "@wdio/globals";
import {
  byText,
  gone,
  NET_WAIT_MS,
  press,
  resolveIntent,
  shown,
  typeInto,
  waitUntil,
} from "../../../walk/helpers.ts";
import { closeModal, openSettings } from "../../../walk/nav.ts";
import { contextMenu } from "../../../walk/rows-community.ts";
import {
  type Peer,
  peerJoinCommunity,
  peerOwnPseudonym,
  startFleet,
  stopFleet,
} from "../../fleet.ts";
import {
  applySkin,
  communitySettings,
  createCommunity,
  createIdentity,
  createInvite,
  newUser,
  openCommunity,
  skinShown,
} from "../../journeys.ts";
import { shot } from "../../shots.ts";
import { sizeWindow, treeLimits } from "../../windows.ts";

const community = `Role Editor ${Date.now() % 100000}`;
const role = "Raiders";

describe("Member roles editor", function () {
  this.timeout(1_200_000);
  let peers: Peer[] = [];

  after(async () => {
    await stopFleet(peers);
  });

  it("opens Roles… on a member and renders grants and revocations from the Host", async () => {
    const user = newUser("role-editor");
    await createIdentity(browser, user);
    await openSettings(browser, "Appearance");
    const skin = await applySkin(browser, user, "Total Chaos");
    await createCommunity(browser, user, community);
    await openCommunity(browser, community);
    await skinShown(browser, skin);
    const invite = await createInvite(browser, user, 1);
    peers = await startFleet(["Bea"]);
    await peerJoinCommunity(peers[0], invite);
    const member = await peerOwnPseudonym(peers[0], community);
    const rowSelector = `.member-item[data-pseudonym="${member}"]`;
    await shown(browser, rowSelector, NET_WAIT_MS);

    await communitySettings(browser, "Roles");
    await (await byText(browser, ".modal-container .form-btn-secondary", "Create Role")).click();
    await typeInto(await shown(browser, 'input[placeholder="Role name..."]'), role);
    await (await byText(browser, ".modal-container .form-btn-primary", "Create")).click();
    await resolveIntent(browser, { passphrase: user.passphrase });
    await byText(browser, ".settings-role-summary", role, NET_WAIT_MS);
    await closeModal(browser);

    const row = await shown(browser, rowSelector);
    const opening = await browser.execute(() => ({ width: innerWidth, height: innerHeight }));
    const minimum = (await treeLimits(browser))?.min;
    if (!minimum) throw new Error("the community window has no served minimum size");
    const submenu = '[aria-label="Timeout duration"]';
    for (const size of ["default", "minimum"] as const) {
      if (size === "minimum") await sizeWindow(browser, minimum);
      await contextMenu(browser, row, "Timeout", true);
      await shown(browser, submenu);
      const fits = await browser.execute((selector) => {
        const menu = document.querySelector(selector);
        const rect = menu?.getBoundingClientRect();
        const rail = document.querySelector(".member-list")?.getBoundingClientRect();
        if (!menu || !rect || !rail) return false;
        const items = Array.from(menu.querySelectorAll('[role="menuitem"]'));
        return (
          rect.left >= 0 && rect.top >= 0 && rect.right <= innerWidth + 1 &&
          rect.right <= rail.right + 1 && rect.bottom <= innerHeight + 1 &&
          menu.scrollHeight <= menu.clientHeight + 1 &&
          menu.scrollWidth <= menu.clientWidth + 1 &&
          items.length > 0 &&
          items.every((item) => {
            const r = item.getBoundingClientRect();
            const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
            return r.left >= rect.left - 1 && r.right <= rect.right + 1 &&
              r.top >= rect.top - 1 && r.bottom <= rect.bottom + 1 && item.contains(hit);
          })
        );
      }, submenu);
      await shot(size === "default" ? "timeout-submenu" : "timeout-submenu-minimum");
      expect(fits).toBe(true);
      if (size === "default") {
        await browser.keys("Escape");
        await browser.keys("Escape");
      } else {
        await press(browser, await byText(browser, `${submenu} [role="menuitem"]`, "5 minutes"), true);
        await resolveIntent(browser, { passphrase: user.passphrase });
        await shown(browser, `${rowSelector} .timeout-indicator`, NET_WAIT_MS);
        await shot("timeout-applied");
      }
      await gone(browser, ".community-member-menu");
    }
    await sizeWindow(browser, opening);

    await browser.execute((el) => {
      const target = el as HTMLElement;
      const box = target.getBoundingClientRect();
      target.dispatchEvent(
        new MouseEvent("contextmenu", {
          bubbles: true,
          cancelable: true,
          button: 2,
          clientX: box.left + box.width / 2,
          clientY: box.top + box.height / 2,
        })
      );
    }, row);
    const rolesItem = await byText(browser, '[data-menu-id="member.roles"]', "Roles…");
    await shot("member-menu-roles");
    await press(browser, rolesItem);
    await byText(browser, ".settings-role-picker .role-picker-item", role);
    // A seated creator passes validation (decision (53)), Owner included, so
    // the Host offers Owner here: enabled, with no refusal drawn.
    const owner = await byText(browser, ".settings-role-picker .role-picker-item", "Owner");
    expect(await (await owner.$("input")).isEnabled()).toBe(true);
    expect(await owner.$(".settings-hint-inline").isExisting()).toBe(false);
    await shot("roles-editor-open");
    const search = await shown(browser, '.member-role-editor input[type="search"]');
    await typeInto(search, "unmatched");
    await byText(browser, ".settings-role-picker [role=status]", "No matching roles");
    await shot("roles-no-matches");
    await typeInto(search, "raid");
    const roleOption = await byText(browser, ".settings-role-picker .member-role-choice", role);
    expect(await browser.$$(".member-role-choice")).toHaveLength(1);
    await search.click();
    await browser.keys("Tab");
    await waitUntil(
      async () =>
        browser.execute(() => {
          const choice = document.activeElement?.closest(".member-role-choice");
          return !!choice && getComputedStyle(choice).outlineStyle === "solid";
        }),
      NET_WAIT_MS,
      "the filtered role did not receive keyboard focus with a visible outline"
    );
    await shot("roles-search");
    expect(await (await roleOption.$("input")).isSelected()).toBe(false);
    await (await roleOption.$("input")).click();
    await resolveIntent(browser, { passphrase: user.passphrase });
    await waitUntil(
      async () => (await roleOption.$("input")).isSelected(),
      NET_WAIT_MS,
      "the role editor did not receive the assignment"
    );
    await shot("roles-editor-assigned");

    await closeModal(browser);
    await waitUntil(
      async () => browser.execute((key) => document.activeElement?.getAttribute("data-pseudonym") === key, member),
      NET_WAIT_MS,
      "closing the editor did not return focus to its member"
    );
    await byText(browser, `${rowSelector} .role-tag`, role, NET_WAIT_MS);
    await shot("roster-role-tag");
    await communitySettings(browser, "Members");
    const memberName = await (await shown(browser, `${rowSelector} .member-name`)).getText();
    const memberRow = await byText(browser, ".settings-member-row", memberName);
    await (await memberRow.$("button=Roles…")).click();
    const revoke = await byText(browser, ".settings-role-picker .role-picker-item", role);
    await (await revoke.$("input")).click();
    await resolveIntent(browser, { passphrase: user.passphrase });
    await waitUntil(
      async () => !(await (await revoke.$("input")).isSelected()),
      NET_WAIT_MS,
      "the role editor did not receive the revocation"
    );
    await closeModal(browser);
    // A member with no role keeps the Host's display role ("member") as
    // its tag, so the check is that no tag names the revoked role.
    await waitUntil(
      async () => {
        const names: string[] = [];
        for (const tag of await browser.$$(`${rowSelector} .role-tag`)) {
          names.push(await tag.getText());
        }
        return !names.includes(role);
      },
      NET_WAIT_MS,
      "the roster kept the revoked role"
    );
    await shot("roles-editor-revoked");
  });
});
