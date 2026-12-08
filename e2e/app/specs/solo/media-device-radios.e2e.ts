import { browser, expect } from "@wdio/globals";
import { byText, shown, waitUntil } from "../../../walk/helpers.ts";
import { closeSettings, openSettings } from "../../../walk/nav.ts";
import { createIdentity, newUser } from "../../journeys.ts";
import { shot } from "../../shots.ts";

const input = '[role="radiogroup"][aria-labelledby^="settings-input-device-label-"]';
const output = '[role="radiogroup"][aria-labelledby^="settings-output-device-label-"]';
const camera = '[role="radiogroup"][aria-labelledby="settings-camera-label"]';

async function checked(group: string): Promise<string> {
  const selector = `${group} input[type="radio"]:checked`;
  const radio = await shown(browser, selector);
  expect(await browser.$$(selector)).toHaveLength(1);
  return radio.getValue();
}

describe("Media device radios", () => {
  it("keeps the Host's selected device checked after reopening settings", async () => {
    await createIdentity(browser, newUser("device-radios"));
    await openSettings(browser, "Audio");
    expect(await checked(input)).toBe("");
    expect(await checked(output)).toBe("");

    // The Linux audio test machine must enumerate an output device. Select
    // its concrete ID, distinct from the empty System Default choice.
    const option = await shown(browser, `${output} input[type="radio"]:not([value=""]):enabled`);
    const id = await option.getValue();
    expect(id).not.toBe("");
    await option.click();
    await waitUntil(
      async () => (await checked(output)) === id,
      30_000,
      "output choice did not stick"
    );
    await shot("media-output-radio-checked");

    await closeSettings(browser);
    await openSettings(browser, "Audio");
    expect(await checked(output)).toBe(id);
    expect(await checked(input)).toBe("");
    await (await byText(browser, ".form-tab", "Video")).click();
    expect(await checked(camera)).toBe("");
    await shot("media-camera-default-checked");
  });
});
