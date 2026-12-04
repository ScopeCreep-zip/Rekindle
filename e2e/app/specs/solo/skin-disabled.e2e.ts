// Visibly disabled (owner ruling), in every built-in pack: a disabled app
// button shows the pack's own disabled art or none, never its normal art, its
// label in text.disabled, and one pack-independent cue, a 1 px dashed outline
// inset on its box (00-rules.css, the region generator's disabled fallback).
//
// Skin controls (Linux critique T1/T20): in each pack that lays a buddy list,
// with nothing selected (so its selection-dependent controls are refused),
// every drawn refused skin node is checked by the kind the Host serves on it
// (`data-disabled-by`), never by pack name: one with the pack's own disabled
// art (`pack`) shows that art with no dashed outline over it; any other
// (`served`, `shell`) keeps the 1 px dashed inset outline; all show
// `not-allowed`. Across the walk both kinds must be seen, so neither check
// passes empty. The app
// button is a real one the Host disables: an enrolled device's "Re-enrol this
// device" in Community Settings (CommunityDeviceStatus). Per pack it checks:
// the outline is dashed, 1 px and inset; the box does not move or resize for
// it; the button's pixels differ from the same button enabled (`disabled`
// lifted by the test for one screenshot, then restored); and hovering the
// disabled button changes none of its pixels.

import { browser, expect } from "@wdio/globals";
import { NET_WAIT_MS, shown, switchTo, waitUntil } from "../../../walk/helpers.ts";
import { BUDDY, openSettings } from "../../../walk/nav.ts";
import { refusalCueFaults, refusalCues } from "../../disabled-look.ts";
import {
  communitySettings,
  createCommunity,
  createIdentity,
  newUser,
  openCommunity,
  type User,
} from "../../journeys.ts";
import { applySkin, skinShown } from "../../journeys_skins.ts";
import { laysWindow } from "../../pack-roles.ts";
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

/** Refused skin nodes seen over the walk, by the kind the Host serves on them. */
interface Seen {
  packArt: number;
  outlined: number;
}

/**
 * The buddy list's refused skin nodes in `pack` (applied as `href`), once its
 * signals are live (the Host's refusals are pack triggers fired from them):
 * each node's refusal cue checked by its served `data-disabled-by`, tallied
 * into `seen`, and the window shot.
 */
async function skinNodeCues(
  pack: { name: string; file: string },
  href: string,
  seen: Seen
): Promise<string[]> {
  await switchTo(browser, BUDDY);
  await skinShown(browser, href);
  await waitUntil(
    async () =>
      await browser
        .$(':is(.skin-tree, .skin-reflow)[data-skin-signals="live"]')
        .isExisting()
        .catch(() => false),
    NET_WAIT_MS,
    `${pack.name}: the buddy list's skin signals never went live`
  );
  const cues = await refusalCues();
  console.log(`[disabled] ${pack.name} skin nodes: ${JSON.stringify(cues)}`);
  for (const c of cues) {
    if (c.by === "pack") seen.packArt += 1;
    else seen.outlined += 1;
  }
  await shot(`${pack.file}-disabled-skin-nodes`);
  return refusalCueFaults(pack.name, cues);
}

/**
 * The app's disabled Re-enrol button in `pack` (applied as `href`), in
 * Community Settings: its dashed inset outline, its box unmoved by hover or
 * by being enabled, hover changing none of its pixels, and its pixels unlike
 * the same button enabled.
 */
async function appButtonLook(
  pack: { name: string; file: string },
  href: string
): Promise<string[]> {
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
  // The pointer away from the button, then its look on screen.
  await browser.execute(() => (document.activeElement as HTMLElement | null)?.blur());
  const disabled = await look();
  if (!disabled) throw new Error("the Re-enrol button is gone");
  const faults: string[] = [];
  if (disabled.outline !== "dashed" || disabled.width !== "1px" || disabled.offset !== "-1px")
    faults.push(
      `${pack.name}: outline ${disabled.outline} ${disabled.width} offset ${disabled.offset}, want dashed 1px inset (-1px)`
    );
  const still = await pixels(disabled.box);
  await (await browser.$(BUTTON)).moveTo();
  // Hovered: the box again (a hover must not move it), and its pixels there.
  const atHover = await look();
  if (atHover?.box.some((v, i) => Math.abs(v - disabled.box[i]) > 0.5))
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
    if (enabled?.box.some((v, i) => Math.abs(v - disabled.box[i]) > 0.5))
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
  return faults;
}

describe("a disabled button is visibly disabled in every built-in pack (owner ruling)", function () {
  // Every pack walked or named: a pack's slow failure (two 120 s waits)
  // ran out the 30 minutes before Simple X and XGlow were reached or
  // reported (Linux: "of 12", neither listed).
  this.timeout(5_400_000);
  const me: User = { ...newUser("disabled"), displayName: "Ari" };

  it("dashed inset outline, no layout shift, pixels unlike the enabled button, hover changes nothing; skin nodes outlined only without pack art", async () => {
    await createIdentity(browser, me);
    await createCommunity(browser, me, COMMUNITY);
    const packs = builtinPacks();
    expect(packs.length).toBeGreaterThan(0);
    const faults: string[] = [];
    const walked: string[] = [];
    // Refused skin nodes seen, by the kind the Host serves on them.
    const seen: Seen = { packArt: 0, outlined: 0 };
    // Settings is opened once, under the default skin, and stays open: an
    // apply never closes it (windows/mod.rs destroys only login, call and
    // popup windows), so no pack's own menu is the walk's route to it.
    await openSettings(browser, "Appearance");
    for (const pack of packs) {
      try {
        const href = await applySkin(browser, me, pack.name);
        if (laysWindow(pack.file, "main")) faults.push(...(await skinNodeCues(pack, href, seen)));
        faults.push(...(await appButtonLook(pack, href)));
        walked.push(pack.file);
      } catch (e) {
        const why = `${pack.file}: not walked: ${(e instanceof Error ? e.message : String(e)).split("\n")[0]}`;
        // Logged at once, so a run cut short still names each pack.
        console.log(`[disabled] ${why}`);
        faults.push(why);
      }
    }
    console.log(`[disabled] walked ${walked.length} of ${packs.length}: ${walked.join(", ")}`);
    console.log(
      `[disabled] refused skin nodes: ${seen.packArt} with pack art, ${seen.outlined} outlined`
    );
    if (seen.packArt === 0)
      faults.push("no refused skin node with the pack's own disabled art was seen in any pack");
    if (seen.outlined === 0)
      faults.push("no refused skin node without pack disabled art was seen in any pack");
    expect(faults).toEqual([]);
    expect(walked).toEqual(packs.map((p) => p.file));
  });
});
