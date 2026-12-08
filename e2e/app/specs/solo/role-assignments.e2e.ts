import { browser, expect } from "@wdio/globals";
import {
  byText,
  NET_WAIT_MS,
  press,
  resolveIntent,
  shown,
  typeInto,
  waitUntil,
} from "../../../walk/helpers.ts";
import { closeModal } from "../../../walk/nav.ts";
import {
  type Peer,
  peerJoinCommunity,
  peerOwnPseudonym,
  startFleet,
  stopFleet,
} from "../../fleet.ts";
import {
  communitySettings,
  createCommunity,
  createIdentity,
  createInvite,
  newUser,
  openCommunity,
} from "../../journeys.ts";
import { shot } from "../../shots.ts";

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
    await createCommunity(browser, user, community);
    await openCommunity(browser, community);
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
    const roleOption = await byText(browser, ".settings-role-picker .role-picker-item", role);
    // The Host refuses Owner here (a grant must rank below the writer's own
    // highest role); the editor draws the box disabled with the Host's reason.
    const owner = await byText(browser, ".settings-role-picker .role-picker-item", "Owner");
    expect(await (await owner.$("input")).isEnabled()).toBe(false);
    expect(await (await owner.$(".settings-hint-inline")).isDisplayed()).toBe(true);
    await shot("roles-editor-open");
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
