// Plan E7.14 S5 (moved from E7.3's e2e/a11y/axe-skins.spec.ts and E7.12's
// layout specs under each skin): every built-in skin, applied for real
// through Settings → Appearance, then axe at WCAG 2.0–2.2 A and AA (the
// level plan E7.3 targets, wiring guide §13) and the geometry checks
// (E7.12) in the buddy list, Settings → Appearance and a community window
// holding a long channel name and a long unbroken URL, each at its
// minimum, default and large size. A skin recolours and redraws the app,
// so contrast, focus and layout must hold under each one, not only under
// the default. Each window is saved as
// e2e/app/out/skins-a11y/<skin>/<window>-<size>.png.

import { mkdirSync } from "node:fs";
import path from "node:path";
import { browser, expect } from "@wdio/globals";
import {
  byText,
  MOD_KEY,
  NET_WAIT_MS,
  resolveIntent,
  shown,
  switchTo,
  waitUntil,
} from "../../../walk/helpers.ts";
import { BUDDY, expectOnlySelectedTab, openSettings, SETTINGS } from "../../../walk/nav.ts";
import { type Violation, violations } from "../../axe.ts";
import { checkGeometry, targetsMetIn, treeFitIn } from "../../geometry.ts";
import type { TreeFit } from "../../geometry-page.ts";
import {
  applySkin,
  createCommunity,
  createIdentity,
  createTextChannel,
  newUser,
  openCommunity,
  postMessage,
  selectChannel,
  skinShown,
  type User,
} from "../../journeys.ts";
import { shot } from "../../shots.ts";
import {
  ACCESSIBLE_VARIANT,
  builtinPacks,
  conforming,
  type SkinPack,
  servedShort,
} from "../../skin-pack.ts";
import {
  BUDDY_LIST,
  COMMUNITY,
  SETTINGS_APPEARANCE,
  type WindowCase,
} from "../../window_cases.ts";
import {
  nativeWayland,
  sizesIn,
  sizeWindow,
  skinLayoutOf,
  spacingOf,
  servedMode,
  treeGrowth,
} from "../../windows.ts";
import { labelNames } from "../../label_in_name.ts";

const OUT = path.join(import.meta.dirname, "..", "..", "out", "skins-a11y");
const PACKS = builtinPacks();

/** `prefix` padded to `n` characters: the longest names the app accepts. */
function longName(prefix: string, n = 64): string {
  return (prefix + "W".repeat(n)).slice(0, n);
}

/**
 * One finding as a key: the window, its size and the check, with axe split
 * by rule and the focus check by element ("buddy-list min: axe
 * color-contrast", "buddy-list min: focus button.menu-bar-item \"Rekindle\"
 * no indicator"). The size's pixels are left out: the name says which.
 */
function keysOf(found: Record<string, unknown>): string[] {
  const keys: string[] = [];
  for (const [key, value] of Object.entries(found)) {
    const [where, check] = [
      key.slice(0, key.indexOf(": ")).replace(/ \d+x\d+$/, ""),
      key.slice(key.indexOf(": ") + 2),
    ];
    if (check === "axe") for (const v of value as Violation[]) keys.push(`${where}: axe ${v.rule}`);
    else if (check === "focus indicators")
      for (const f of value as { el: string; why: string }[])
        keys.push(`${where}: focus ${f.el} ${f.why}`);
    else if (check === "target-size short" || check === "target-size")
      for (const id of value as string[]) keys.push(`${where}: ${check} ${id}`);
    else keys.push(`${where}: ${check}`);
  }
  return keys.sort();
}

/**
 * Known failures, held strictly (plan E7.14 S5, the lead's ruling
 * 2026-11-20): each skin's findings must be exactly these, so a new one
 * fails and so does a fixed one (drop its key in the fix's merge). Taken
 * from a run, never widened silently; re-baselined against the SK0 round.
 * Taken from round 10 + S5 on macOS (four runs, the same keys apart from
 * UNSETTLED); Linux's from crit49 (#54 125bc59a1), per display, holding
 * only keys at or below trunk (a key above trunk is fixed, never held):
 * - `window flex contract`: Simple X's buddy list (macOS).
 * - `ellipsized text …`: SpaceCowboy at min size (macOS).
 * - `axe color-contrast`: Combat and Alloy (the light bases), buddy list
 *   and community window, on macOS only.
 * - `target-size HelpMenu`: SpaceCowboy's buddy list on Wayland (the pack's authored Help title box; pack geometry, not Host-placed).
 * The holds are per platform (the lead's ruling, 2026-11-21), each exact.
 *
 * Why the contrast keys differ (probe 2026-11-21, macOS): axe flags the
 * menubar's "Calls" and "Help" (#8fb9d7 on #e6e6e6, 1.66:1) and the buddy
 * tabs (Communities #8fb9d7 on #ffffff, 2.08:1; the active Friends #3491d8
 * on #ffffff, 3.39:1). Those foregrounds are the elements' own computed
 * `color`, the dark base's text tokens, unchanged under the light skins:
 * the same CSS on either engine. So macOS's result is the true one, an
 * app finding (the menubar and buddy tabs do not take the light skins'
 * text colours). WebKitGTK's axe returns none of them; the likeliest
 * reason is that it cannot resolve a solid background behind them and
 * files them "incomplete", as macOS does for the titlebar and identity
 * bar (`bgGradient`). Linux's incomplete list would confirm it.
 */
/** A run's holds are its platform's, and on Linux its display's: a native
 *  Wayland window is audited once at the size it opened at (`opened`), an
 *  x11 one at each of its sizes, so the two never share a key. */
type Run = "darwin" | "linux-x11" | "linux-wl";
const KNOWN_ON: Record<Run, Record<string, string[]>> = {
  darwin: {
    spacecowboy: [
      "buddy-list min: ellipsized text showing fewer than 4 letters or digits",
      "community min: ellipsized text showing fewer than 4 letters or digits",
    ],
    "simple-x": [
      "buddy-list default: window flex contract",
      "buddy-list large: window flex contract",
    ],
    combat: [
      "buddy-list default: axe color-contrast",
      "buddy-list large: axe color-contrast",
      "buddy-list min: axe color-contrast",
      "community default: axe color-contrast",
      "community large: axe color-contrast",
      "community min: axe color-contrast",
    ],
    alloy: [
      "buddy-list default: axe color-contrast",
      "buddy-list large: axe color-contrast",
      "buddy-list min: axe color-contrast",
      "community default: axe color-contrast",
      "community large: axe color-contrast",
      "community min: axe color-contrast",
    ],
  },
  // crit49 (125bc59a1, Linux x11): SpaceCowboy's ellipsized-text and Simple
  // X's flex-contract holds no longer fire; the Communities tab's text-fit
  // keys (above trunk) are fixed, not held.
  "linux-x11": {},
  // crit49 (Linux wl; trunk has no wl measurements to compare against):
  // SpaceCowboy's Help menu title is under 24 px at the opened size. It is
  // the pack's authored Help title box, held under the same pack-geometry
  // rule as the title-bar buttons (lead, 2026-12-03). Anything Host-placed
  // that comes up short is fixed, never held. The spacing, flex-contract and
  // Communities text-fit keys there are Host-owned: fixed, not held.
  "linux-wl": {
    spacecowboy: ["buddy-list opened: target-size HelpMenu"],
  },
};
/**
 * Faithful skin; conforming alternate = builtin:symbiosis-access (plan SK14,
 * WCAG 2.2 5.2.1 conforming alternate version). The Xfire skins keep their
 * art's small controls: a served-short control's 24 px target would cross a
 * neighbour's. Such a finding is held only where the pack's geometry is
 * the reason: the Host's reviewed golden serves that control short in that
 * window (`servedShort`); any other undersized control fails. Read from the
 * golden, never pinned by hand: round 26's pins went stale as the Host
 * grew targets (Linux skc46t: Symbiosis measured [] against 9 pins).
 */
function heldByGeometry(file: string, key: string): boolean {
  const m = /^(buddy-list|community) [^:]+: target-size short (\S+)$/.exec(key);
  return m !== null && servedShort(file).has(`${m[1]}: ${m[2]}`);
}
/** This run's holds; a platform without a list of its own holds nothing. */
const KNOWN: Record<string, string[]> =
  process.platform === "darwin"
    ? KNOWN_ON.darwin
    : process.platform === "linux"
      ? KNOWN_ON[nativeWayland(browser) ? "linux-wl" : "linux-x11"]
      : {};

/**
 * Findings that come and go between runs of one build, so neither a pass
 * nor a hold can be strict; passed over by exact text, and logged each
 * run. After Settings opens from the buddy list's menubar (its only
 * route), the Rekindle trigger may keep focus and Kobalte's
 * data-highlighted and take a moved focus back once (present in two runs,
 * absent in two). Owed the owner's by-hand check (mouse and keyboard →
 * Settings → back to the buddy list → Tab); it decides whether these
 * become a fix or go.
 */
const UNSETTLED = new Set(
  ["min", "default", "large"]
    .map((size) => `buddy-list ${size}: focus button.menu-bar-item "Rekindle" no indicator`)
    .concat([
      `buddy-list min: focus button.xfire-titlebar-btn.xfire-titlebar-btn-minimize "\u2014" not focusable`,
    ])
    // The same take-back in a skin's tree: Symbiosis's first control after
    // the menu bar (its logo is a label since plan BR), round 26.
    .concat([`buddy-list min: focus div.skin-tree-button[ButtonMinimize] not focusable`])
);

const LONG_URL = `https://example.com/${"averyveryverylongpathsegment".repeat(12)}?q=${"x".repeat(80)}`;

describe("every built-in skin keeps the app accessible and laid out", function () {
  this.timeout(1_800_000);
  const me: User = { ...newUser("skins"), displayName: longName("Skins_") };
  const community = longName("Community_", 100);
  const channel = longName("channel_", 100);
  let communityHandle = "";

  before(async () => {
    await createIdentity(browser, me);
    await createCommunity(browser, me, community);
    await openCommunity(browser, community);
    communityHandle = await browser.getWindowHandle();
    await createTextChannel(browser, me, channel);
    await selectChannel(browser, channel);
    await postMessage(browser, me, LONG_URL);
    await postMessage(browser, me, "a second message");
    await openSettings(browser, "Appearance");
  });

  /**
   * Axe's undersized targets split by the rule the Host serves each one
   * (plan SK7 `NodeTarget.rule`): `short` nodes by their skin node id, the
   * rest by id or, outside the tree, their selector. A tree control axe
   * flags whose press box (plan SK12: a cut area takes its press on a
   * `::before`, its art box none) meets WCAG 2.5.8 (`met`) is no finding,
   * a short one too: short says why it is under 24 px, and 2.5.8's spacing
   * exception may still hold for it.
   */
  async function targetNodes(
    selectors: string[],
    met: string[]
  ): Promise<{ short: string[]; other: string[] }> {
    return (await browser.execute(
      async (sels: string[], met: string[]) => {
        type Node = { id: string; target?: { rule: string }; children?: Node[] };
        const w = window as unknown as {
          __TAURI_INTERNALS__: {
            invoke(cmd: string, args: unknown): Promise<{ value: { shells?: { root: Node[] }[] } }>;
          };
        };
        const rules = new Map<string, string>();
        const walk = (n: Node): void => {
          if (n.target) rules.set(n.id, n.target.rule);
          for (const c of n.children ?? []) walk(c);
        };
        for (const shell of (await w.__TAURI_INTERNALS__.invoke("get_skin", { id: null })).value
          .shells ?? [])
          shell.root.forEach(walk);
        const short: string[] = [];
        const other: string[] = [];
        for (const sel of sels) {
          const id = document.querySelector(sel)?.closest<HTMLElement>("[data-skin-node]")
            ?.dataset.skinNode;
          // A control meeting 2.5.8 at its press box is no finding, served short or not.
          if (met.includes(sel)) continue;
          if (id && rules.get(id) === "short") short.push(id);
          else other.push(id ?? sel);
        }
        return { short: short.sort(), other: other.sort() };
      },
      selectors,
      met
    )) as { short: string[]; other: string[] };
  }

  /**
   * What the Appearance picker gets wrong about the shown skin (plan SK14):
   * the accessible variant's row reads "Meets target sizes" and no pointer
   * shows; a faithful skin shows the pointer naming the accessible skin.
   */
  async function pickerSays(conforming: boolean): Promise<string[]> {
    return (await browser.execute(
      (conforming: boolean, alt: string) => {
        const out: string[] = [];
        const pointer = document.querySelector(".skin-alternate");
        const access =
          document.querySelector(".skin-row-shown .skin-access")?.textContent?.trim() ?? "";
        if (conforming) {
          if (pointer) out.push("a pointer shows on the conforming skin");
          if (!access.startsWith("Meets target sizes")) out.push(`its line reads "${access}"`);
        } else {
          if (!pointer) out.push("no pointer to the accessible skin");
          else if (!(pointer.textContent ?? "").includes(alt))
            out.push(`the pointer reads "${(pointer.textContent ?? "").trim()}"`);
          if (!/control(s)? under 24 px/.test(access)) out.push(`its line reads "${access}"`);
        }
        return out;
      },
      conforming,
      ACCESSIBLE_VARIANT.name
    )) as string[];
  }

  /**
   * Whether Mod+, in the buddy list opens Settings at Appearance (plan SK14):
   * Settings is moved to About first, so only the chord can bring it back.
   */
  async function appearanceChordOpens(): Promise<boolean> {
    await switchTo(browser, SETTINGS);
    await (await byText(browser, ".form-tab", "About")).click();
    await switchTo(browser, BUDDY);
    await browser.keys([MOD_KEY, ","]);
    await switchTo(browser, SETTINGS);
    try {
      await expectOnlySelectedTab(browser, "Appearance");
      return true;
    } catch {
      return false;
    }
  }

  /** Axe and geometry findings in the window `browser` is in, at each of `w`'s sizes, keyed by window and size. */
  async function audit(
    pack: SkinPack,
    w: WindowCase,
    withData: boolean
  ): Promise<Record<string, unknown>> {
    const found: Record<string, unknown> = {};
    const dir = path.join(OUT, pack.file);
    mkdirSync(dir, { recursive: true });
    const fits: [string, TreeFit][] = [];
    // A native Wayland window cannot resize itself (xdg-shell): it is
    // audited once, at the size it opened at, in whatever layout that size
    // lays (ADR 0024); elsewhere at each of `w`'s sizes, held to the served minimum.
    const wayland = nativeWayland(browser);
    const opened = (await browser.execute(() => ({
      width: window.innerWidth,
      height: window.innerHeight,
    }))) as { width: number; height: number };
    for (const [sizeName, size] of wayland
      ? [["opened", opened] as const]
      : await sizesIn(browser, w)) {
      if (!wayland) await sizeWindow(browser, size);
      await browser.saveScreenshot(path.join(dir, `${w.name}-${sizeName}.png`));
      const where = `${w.name} ${sizeName} ${size.width}x${size.height}`;
      const mode = await skinLayoutOf(browser);
      console.log(
        `[a11y] ${pack.file} ${where}: the window lays its skin ${mode ?? "with no frame"}`
      );
      // ADR 0024: a mode other than the one the served limits call for.
      const served = mode ? await servedMode(browser, size) : undefined;
      if (served) {
        console.log(`[a11y] ${pack.file} ${where}: ${served.why}`);
        if (mode !== served.want) found[`${where}: layout`] = `lays ${mode}; ${served.why}`;
      }
      const all = await violations(browser);
      // Target size per node (plan SK7): a node the Host serves `short` (its
      // 24 px target would cross a neighbour's, pinned in targets-short.txt)
      // is named as such; any other undersized node is a regression.
      const axe = all.filter((v) => v.rule !== "target-size");
      if (axe.length > 0) found[`${where}: axe`] = axe;
      const small = all.find((v) => v.rule === "target-size");
      if (small) {
        const { short, other } = await targetNodes(
          small.nodes,
          await targetsMetIn(browser, ".app-frame", small.nodes)
        );
        if (short.length > 0) found[`${where}: target-size short`] = short;
        if (other.length > 0) found[`${where}: target-size`] = other;
      }
      const fit = await treeFitIn(browser, ".app-frame");
      if (fit) fits.push([where, fit]);
      const geometry = await checkGeometry(browser, ".app-frame", {
        spacing: spacingOf(w, fit ? "authored" : mode, withData),
        panes: withData ? (w.panes ?? []) : [],
        overlapAllow: w.overlapAllow,
      });
      for (const [check, value] of Object.entries(geometry)) found[`${where}: ${check}`] = value;
    }
    const growth = treeGrowth(fits);
    if (growth.length > 0) found[`${w.name}: tree does not grow with the window`] = growth;
    return found;
  }

  it("a faithful skin's pointer names the accessible skin's radio, one action away (plan SK14)", async () => {
    // A skin the Host serves controls under 24 px, which the pointer is for.
    const faithful = PACKS.find((p) => !conforming(p.file));
    if (!faithful) throw new Error("no skin serves a control under 24 px");
    await applySkin(browser, me, faithful.name);
    await shown(browser, ".skin-alternate");
    // Appearance with a faithful skin in use: its "N controls under 24 px"
    // rows and the notice pointing at the accessible skin.
    await shot("picker-faithful");
    // One control per action (crit49: a "Use …" button beside the radio):
    // the pointer holds no control and describes the radio group, whose
    // accessible skin's radio picks it.
    const pointer = (await browser.execute(() => {
      const hint = document.querySelector(".skin-alternate");
      const group = document.querySelector(".skin-list[role=radiogroup]");
      return {
        controls: hint ? hint.querySelectorAll("button, a[href], input, [role=button]").length : -1,
        describes:
          !!hint?.id &&
          (group?.getAttribute("aria-describedby") ?? "").split(/\s+/).includes(hint.id),
      };
    })) as { controls: number; describes: boolean };
    expect(pointer).toEqual({ controls: 0, describes: true });
    let radio: WebdriverIO.Element | undefined;
    for (const r of await browser.$$(".skin-row")) {
      if ((await (await r.$(".skin-name")).getText()).trim() === ACCESSIBLE_VARIANT.name)
        radio = await r.$("input[type=radio]");
    }
    if (!radio) throw new Error(`no radio for ${ACCESSIBLE_VARIANT.name}`);
    await radio.click();
    await resolveIntent(browser, { passphrase: me.passphrase, appearMs: 1500 });
    await waitUntil(
      async () =>
        (await (await browser.$(".skin-row-shown .skin-name")).getText()).trim() ===
        ACCESSIBLE_VARIANT.name,
      NET_WAIT_MS,
      `${ACCESSIBLE_VARIANT.name} never became the skin in use`
    );
    await shot("picker-accessible");
  });

  for (const pack of PACKS) {
    const held = (KNOWN[pack.file] ?? []).length;
    it(`${pack.name}: axe and geometry hold in the buddy list, Appearance and a community window${held ? ` (${held} known failure${held === 1 ? "" : "s"})` : ""}`, async () => {
      const href = await applySkin(browser, me, pack.name);
      const found: Record<string, unknown> = {};
      // Plan SK14: the picker says how the shown skin sizes its controls and,
      // for a faithful skin, points one action away to the accessible one.
      const picker = await pickerSays(conforming(pack.file));
      if (picker.length > 0) found["appearance: picker"] = picker;
      Object.assign(found, await audit(pack, SETTINGS_APPEARANCE, true));
      // Each window is audited once it shows this skin (its own link, SK4).
      await switchTo(browser, BUDDY);
      await skinShown(browser, href);
      Object.assign(found, await audit(pack, BUDDY_LIST, false));
      // Plan SK14: label words name their control, and the accessible skin
      // is one keyboard step away.
      // Label words over the pack's authored buttons (ADR 0024: only where the buddy list lays authored).
      if ((await skinLayoutOf(browser)) === "authored") {
        const misnamed = await labelNames(browser);
        if (misnamed.length > 0) found["buddy-list: label words not the control's name"] = misnamed;
      }
      if (!(await appearanceChordOpens()))
        found["buddy-list: Mod+, does not open Appearance"] = true;
      await browser.switchToWindow(communityHandle);
      await skinShown(browser, href);
      Object.assign(found, await audit(pack, COMMUNITY, true));
      const all = keysOf(found);
      // The run's findings as keys, to re-baseline from (no silent widening: a changed hold is a reviewed edit).
      console.log(`[keys] ${pack.file} ${JSON.stringify(all)}`);
      // The values behind each finding not held, so a failure names its elements.
      const held = new Set(KNOWN[pack.file] ?? []);
      const detail = Object.entries(found).filter(([k, v]) =>
        keysOf({ [k]: v }).some((key) => !held.has(key) && !heldByGeometry(pack.file, key))
      );
      if (detail.length > 0)
        console.log(
          `[detail] ${pack.file} ${JSON.stringify(Object.fromEntries(detail)).slice(0, 20_000)}`
        );
      const unsettled = all.filter((k) => UNSETTLED.has(k));
      if (unsettled.length > 0)
        console.log(`[unsettled] ${pack.file} ${JSON.stringify(unsettled)}`);
      expect(all.filter((k) => !UNSETTLED.has(k) && !heldByGeometry(pack.file, k))).toEqual(
        KNOWN[pack.file] ?? []
      );
    });
  }
});
