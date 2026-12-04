// Visibly disabled (owner ruling), in every built-in pack, in the skin's own
// disabled look: a disabled button shows the pack's own disabled art or none,
// never its normal art, its label in text.disabled on the unfilled ground,
// and no dashed outline (Linux #83: the dash read as a debug box over the
// pack's art; 00-rules.css). The button is a real one the Host disables: an
// enrolled device's "Re-enrol this device" in Community Settings
// (CommunityDeviceStatus). Per pack it checks: no dashed or dotted outline;
// the box does not move or resize between enabled and disabled; the
// button's pixels differ from the same button enabled (`disabled` lifted by
// the test for one screenshot, then restored); and hovering the disabled
// button changes none of its pixels.

import { browser, expect } from "@wdio/globals";
import { NET_WAIT_MS, shown, waitUntil } from "../../../walk/helpers.ts";
import { openSettings } from "../../../walk/nav.ts";
import {
  communitySettings,
  createCommunity,
  createIdentity,
  newUser,
  openCommunity,
  type User,
} from "../../journeys.ts";
import { applySkin, skinShown } from "../../journeys_skins.ts";
import { decodePng } from "../../png.ts";
import { shot } from "../../shots.ts";
import { builtinPacks } from "../../skin-pack.ts";

const COMMUNITY = "Disabled Look";
// Community Settings' row (the modal), not the main pane's device notice,
// which mounts the same status and button (#53).
const BUTTON = ".modal-container .community-device-enrol";

interface Look {
  outline: string;
  width: string;
  offset: string;
  box: number[];
}

/**
 * The button's outline and box, as the engine computes them, after it is
 * scrolled into view: every box and crop is taken where the button is on
 * screen (a hover scrolls it there, which moved the box from y 771 to 151).
 */
async function look(): Promise<Look | null> {
  return (await browser.execute((sel: string) => {
    const el = document.querySelector<HTMLElement>(sel);
    if (!el) return null;
    el.scrollIntoView({ block: "center", inline: "nearest" });
    const cs = getComputedStyle(el);
    const r = el.getBoundingClientRect();
    return {
      outline: cs.outlineStyle,
      width: cs.outlineWidth,
      offset: cs.outlineOffset,
      box: [r.left, r.top, r.width, r.height],
    };
  }, BUTTON)) as Look | null;
}

/** The button's pixels in a screenshot of the window, in screenshot pixels. */
async function pixels(box: number[]): Promise<Uint8Array> {
  const shot = decodePng(Buffer.from(await browser.takeScreenshot(), "base64"));
  const scale = shot.width / ((await browser.execute(() => window.innerWidth)) as number);
  const [x0, y0] = [Math.floor(box[0] * scale), Math.floor(box[1] * scale)];
  const [w, h] = [Math.ceil(box[2] * scale), Math.ceil(box[3] * scale)];
  const out = new Uint8Array(w * h * 4);
  for (let y = 0; y < h; y++) {
    const from = ((y0 + y) * shot.width + x0) * 4;
    out.set(shot.data.subarray(from, from + w * 4), y * w * 4);
  }
  return out;
}

function differing(a: Uint8Array, b: Uint8Array): number {
  let n = 0;
  for (let i = 0; i < a.length; i += 4) {
    if (a[i] !== b[i] || a[i + 1] !== b[i + 1] || a[i + 2] !== b[i + 2] || a[i + 3] !== b[i + 3])
      n += 1;
  }
  return n;
}

/**
 * The enrolled device's notice in the Settings row: the Host's status kind it
 * carries, and whether it is drawn in the error role (its colour equal to
 * danger.text, resolved on a probe in the same place).
 */
async function noticeTone(): Promise<{ status: string | null; colour: string; isDanger: boolean }> {
  return (await browser.execute(() => {
    const n = document.querySelector<HTMLElement>(
      '.modal-container .community-device-notice[role="status"]'
    );
    if (!n) return { status: null, colour: "", isDanger: false };
    const probe = document.createElement("span");
    probe.style.color = "var(--color-xfire-danger-text)";
    n.parentElement?.appendChild(probe);
    const danger = getComputedStyle(probe).color;
    probe.remove();
    const colour = getComputedStyle(n).color;
    return { status: n.dataset.deviceStatus ?? null, colour, isDanger: colour === danger };
  })) as { status: string | null; colour: string; isDanger: boolean };
}

/** Disabled skin nodes in this window drawn with a dashed or dotted outline (Linux #83). */
async function dashedSkinNodes(): Promise<string[]> {
  return (await browser.execute(() =>
    Array.from(
      document.querySelectorAll<HTMLElement>(
        ':is(.skin-tree, .skin-reflow) [data-skin-node][aria-disabled="true"]'
      )
    )
      .filter((e) => ["dashed", "dotted"].includes(getComputedStyle(e).outlineStyle))
      .map((e) => `${e.dataset.skinNode} (${e.dataset.disabledBy ?? "?"})`)
  )) as string[];
}

/** Lift or restore the Host's `disabled` on the button (for the enabled comparison only). */
async function setDisabled(on: boolean): Promise<void> {
  await browser.execute(
    (sel: string, value: boolean) => {
      const el = document.querySelector<HTMLButtonElement>(sel);
      if (el) el.disabled = value;
    },
    BUTTON,
    on
  );
}

describe("a disabled button is visibly disabled in every built-in pack (owner ruling)", function () {
  // Every pack walked or named: a pack's slow failure (two 120 s waits)
  // ran out the 30 minutes before Simple X and XGlow were reached or
  // reported (Linux: "of 12", neither listed).
  this.timeout(5_400_000);
  const me: User = { ...newUser("disabled"), displayName: "Ari" };

  it("the skin's disabled look with no dashed outline, no layout shift, pixels unlike the enabled button, hover changes nothing", async () => {
    await createIdentity(browser, me);
    await createCommunity(browser, me, COMMUNITY);
    const packs = builtinPacks();
    expect(packs.length).toBeGreaterThan(0);
    const faults: string[] = [];
    const walked: string[] = [];
    // Settings is opened once, under the default skin, and stays open: an
    // apply never closes it (windows/mod.rs destroys only login, call and
    // popup windows), so no pack's own menu is the walk's route to it.
    await openSettings(browser, "Appearance");
    for (const pack of packs) {
      try {
        const href = await applySkin(browser, me, pack.name);
        await openCommunity(browser, COMMUNITY);
        await skinShown(browser, href);
        await communitySettings(browser, "Overview");
        await shown(browser, BUTTON, NET_WAIT_MS);
        await waitUntil(
          async () =>
            (await browser.execute(
              (sel: string) => document.querySelector<HTMLButtonElement>(sel)?.disabled ?? false,
              BUTTON
            )) as boolean,
          NET_WAIT_MS,
          `${pack.name}: the enrolled device's Re-enrol button is not disabled by the Host`
        );
        // Linux #83 (states, finding 2): no disabled skin node draws a dash.
        const dashed = await dashedSkinNodes();
        if (dashed.length > 0)
          faults.push(`${pack.name}: disabled skin nodes drawn dashed: ${dashed.join(", ")}`);
        // Linux #83 (states, finding 3): the healthy standing is no error.
        const tone = await noticeTone();
        if (tone.status !== "enrolled" || tone.isDanger)
          faults.push(
            `${pack.name}: the enrolled notice reads ${JSON.stringify(tone)}, want status enrolled in a non-error colour`
          );
        // The pointer away from the button, then its look on screen.
        await browser.execute(() => (document.activeElement as HTMLElement | null)?.blur());
        const disabled = await look();
        if (!disabled) throw new Error("the Re-enrol button is gone");
        if (disabled.outline === "dashed" || disabled.outline === "dotted")
          faults.push(
            `${pack.name}: outline ${disabled.outline} ${disabled.width} offset ${disabled.offset}, want the skin's disabled look with no dashed outline`
          );
        const still = await pixels(disabled.box);
        await (await browser.$(BUTTON)).moveTo();
        // Hovered: the box again (a hover must not move it), and its pixels there.
        const atHover = await look();
        if (atHover && atHover.box.some((v, i) => Math.abs(v - disabled.box[i]) > 0.5))
          faults.push(
            `${pack.name}: hovering moved the disabled button (${JSON.stringify(disabled.box)} to ${JSON.stringify(atHover.box)})`
          );
        const hovered = await pixels(atHover?.box ?? disabled.box);
        const hoverChange = differing(still, hovered);
        if (hoverChange !== 0)
          faults.push(`${pack.name}: hovering the disabled button changed ${hoverChange} px`);
        await shot(`${pack.file}-disabled`);
        await setDisabled(false);
        try {
          const enabled = await look();
          if (enabled && enabled.box.some((v, i) => Math.abs(v - disabled.box[i]) > 0.5))
            faults.push(
              `${pack.name}: the box moves between enabled ${JSON.stringify(enabled.box)} and disabled ${JSON.stringify(disabled.box)}`
            );
          await browser.execute(() => (document.activeElement as HTMLElement | null)?.blur());
          // At rest: the pointer off the button, so the enabled look is its normal one.
          await (await browser.$("body")).moveTo({ xOffset: 1, yOffset: 1 });
          const normal = await pixels(enabled?.box ?? disabled.box);
          const unlike = differing(still, normal);
          console.log(
            `[disabled] ${pack.name}: ${unlike} of ${still.length / 4} px differ from the enabled button; hover changed ${hoverChange}`
          );
          if (unlike === 0)
            faults.push(`${pack.name}: the disabled button looks exactly like the enabled one`);
        } finally {
          await setDisabled(true);
        }
        walked.push(pack.file);
      } catch (e) {
        const why = `${pack.file}: not walked: ${(e instanceof Error ? e.message : String(e)).split("\n")[0]}`;
        // Logged at once, so a run cut short still names each pack.
        console.log(`[disabled] ${why}`);
        faults.push(why);
      }
    }
    console.log(`[disabled] walked ${walked.length} of ${packs.length}: ${walked.join(", ")}`);
    expect(faults).toEqual([]);
    expect(walked).toEqual(packs.map((p) => p.file));
  });
});
