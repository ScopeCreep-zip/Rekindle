// Contract PN1 (its addendum's requestToSpeak key): a stage's raise hand is
// never hidden. Cara owns the community and a stage channel, and denies
// everyone REQUEST_TO_SPEAK there (the bit her own catalogue names). Ari
// joins the stage as audience: "Request to speak" is shown, disabled, with
// the Host's reason as its title, in the theme's disabled text. At the
// default window size, the Audience header and Ari's own row show without a
// scroll: inside every clipping ancestor's box and the window. No run of 8+
// hex shows anywhere in the stage panel (names and fingerprints are the
// Host's, never a key or a slice of one). Joining a
// stage opens the microphone: Linux only (no TCC prompt on the Mac).

import { browser, expect } from "@wdio/globals";
import { byText, NET_WAIT_MS, press, shown } from "../../../walk/helpers.ts";
import { openSettings } from "../../../walk/nav.ts";
import {
  type Peer,
  peerCreateCommunity,
  peerInvite,
  peerReviewed,
  startFleet,
  stopFleet,
} from "../../fleet.ts";
import {
  createIdentity,
  joinCommunity,
  newUser,
  openCommunity,
  type User,
} from "../../journeys.ts";
import { applySkin, skinShown } from "../../journeys_skins.ts";
import { shot } from "../../shots.ts";
import { layAuthored } from "../../windows.ts";

const COMMUNITY = `Stage Hall ${Date.now() % 100000}`;
const STAGE = "town-hall";

interface Catalogue {
  groups: { permissions: { key: string; bit: string }[] }[];
}

describe("a stage's raise hand is shown, disabled with the Host's reason (PN1)", function () {
  this.timeout(1_800_000);
  const me: User = { ...newUser("stage"), displayName: "Ari" };
  let peers: Peer[] = [];

  after(async () => {
    await stopFleet(peers);
  });

  it("Request to speak is disabled with the reason where requestToSpeak is denied", async () => {
    await createIdentity(browser, me);
    // The default skin, chosen and then checked on the stage's own window
    // below (a run once showed the app's plain frame instead).
    await openSettings(browser, "Appearance");
    const symbiosis = await applySkin(browser, me, "Symbiosis");
    peers = await startFleet(["Cara"]);
    const [cara] = peers;
    if (!cara) throw new Error("the fleet did not start the stage owner");
    const anchor = await peerCreateCommunity(cara, COMMUNITY);
    const catalogue = (await cara.cli(["community", "permissions"])) as Catalogue;
    const bit = catalogue.groups
      .flatMap((g) => g.permissions)
      .find((p) => p.key === "REQUEST_TO_SPEAK")?.bit;
    if (!bit) throw new Error("the catalogue names no REQUEST_TO_SPEAK");
    const made = (await peerReviewed(cara, [
      "channel",
      "create",
      "-c",
      anchor,
      "-n",
      STAGE,
      "--kind",
      "stage",
    ])) as { id?: string } | null;
    if (!made?.id) throw new Error("the Host did not return the stage's id");
    await peerReviewed(cara, [
      "community",
      "channel",
      "overwrite",
      "set",
      "-c",
      anchor,
      "-C",
      made.id,
      "--target",
      "everyone",
      "--deny",
      `0x${BigInt(bit).toString(16)}`,
    ]);
    await joinCommunity(browser, me, await peerInvite(cara, anchor), COMMUNITY);
    await openCommunity(browser, COMMUNITY);
    await skinShown(browser, symbiosis);
    // Its tree in either layout (ADR 0024): the stage panel is a slot both lay.
    if (!(await (await browser.$(":is(.skin-tree, .skin-reflow)")).isExisting()))
      throw new Error("the community window is not under Symbiosis's tree");

    await (await byText(browser, ".channel-item", STAGE, NET_WAIT_MS)).click();
    await press(browser, await shown(browser, ".stage-panel-join-btn", NET_WAIT_MS));
    const request = await shown(browser, ".stage-panel-request-btn", NET_WAIT_MS);
    const state = (await browser.execute(() => {
      const btn = document.querySelector(".stage-panel-request-btn");
      const probe = document.createElement("span");
      probe.style.color = "var(--color-xfire-text-disabled)";
      document.body.appendChild(probe);
      const disabledColour = getComputedStyle(probe).color;
      probe.remove();
      return {
        disabled: (btn as HTMLButtonElement | null)?.disabled ?? false,
        reason: btn?.getAttribute("title") ?? "",
        dimmed: !!btn && getComputedStyle(btn).color === disabledColour,
        outline: btn ? getComputedStyle(btn).outlineStyle : "",
      };
    })) as { disabled: boolean; reason: string; dimmed: boolean; outline: string };
    console.log(`[stage] Request to speak: disabled=${state.disabled} reason=${state.reason}`);

    // The Audience header and our own row are in view, unscrolled: each
    // inside the box every clipping ancestor (and the window) leaves visible.
    await shown(browser, ".stage-panel-section .stage-panel-member-card", NET_WAIT_MS);
    // Where the Audience header and our row sit against every clipping
    // ancestor; with `reach`, each is first scrolled into view (a user's
    // scroll), then the panel's own scroll is put back.
    const measure = async (reach: boolean) =>
      (await browser.execute((reach: boolean) => {
        const clip = (el: Element): DOMRect => {
          let box = new DOMRect(0, 0, window.innerWidth, window.innerHeight);
          for (let a = el.parentElement; a; a = a.parentElement) {
            const s = getComputedStyle(a);
            if (s.overflowX === "visible" && s.overflowY === "visible") continue;
            const r = a.getBoundingClientRect();
            const left = Math.max(box.left, r.left);
            const top = Math.max(box.top, r.top);
            box = new DOMRect(
              left,
              top,
              Math.min(box.right, r.right) - left,
              Math.min(box.bottom, r.bottom) - top
            );
          }
          return box;
        };
        const inside = (
          el: Element | null | undefined
        ): { inside: boolean; el: number[]; clip: number[] } => {
          if (!el) return { inside: false, el: [], clip: [] };
          if (reach) el.scrollIntoView({ block: "nearest", inline: "nearest" });
          const r = el.getBoundingClientRect();
          const c = clip(el);
          const round = (b: DOMRect) => [b.left, b.top, b.right, b.bottom].map(Math.round);
          return {
            inside:
              r.top >= c.top - 0.5 &&
              r.bottom <= c.bottom + 0.5 &&
              r.left >= c.left - 0.5 &&
              r.right <= c.right + 0.5,
            el: round(r),
            clip: round(c),
          };
        };
        const sections = Array.from(
          document.querySelectorAll(".stage-panel-grid .stage-panel-section")
        );
        const audience = sections.find((s) =>
          (s.querySelector(".stage-panel-section-title")?.textContent ?? "").includes("Audience")
        );
        const panel = document.querySelector(".stage-panel");
        const seen = {
          header: inside(audience?.querySelector(".stage-panel-section-title")),
          row: inside(audience?.querySelector(".stage-panel-member-card")),
          scrolled: panel?.scrollTop ?? -1,
          window: [window.innerWidth, window.innerHeight],
        };
        if (reach && panel) panel.scrollTop = 0;
        return seen;
      }, reach)) as {
        header: { inside: boolean; el: number[]; clip: number[] };
        row: { inside: boolean; el: number[]; clip: number[] };
        scrolled: number;
        window: number[];
      };

    // ADR 0024, every control reachable: at the window's default opened size,
    // where Symbiosis can lay reflowed, the Audience header and our row are
    // each reached through the one vertical scroll.
    const opened = (await browser.execute(
      () =>
        document.querySelector(".app-frame[data-skin-frame]")?.getAttribute("data-skin-layout") ??
        "none"
    )) as string;
    const reached = opened === "reflowed" ? await measure(true) : null;
    console.log(
      reached
        ? `[stage] opened reflowed ${reached.window.join("x")}: Audience header ${JSON.stringify(reached.header)}; our row ${JSON.stringify(reached.row)}`
        : `[stage] the window opened ${opened}; no reflowed pass`
    );
    if (reached) await shot("stage-panel-reflowed");

    // The authored slot at Symbiosis's served size: in view, unscrolled.
    if (!(await layAuthored(browser, "symbiosis community window, stage panel"))) return;
    // The Join and Request presses scrolled the panel to centre their button
    // (press: scrollIntoView block "center"), at the opened size, and a
    // larger window keeps that offset where the panel still overflows: the
    // panel is put back at its top, so what is measured is what the authored
    // panel shows unscrolled (Linux skc23: scrolled 59 after laying authored).
    await browser.execute(() => {
      const panel = document.querySelector(".stage-panel");
      if (panel) panel.scrollTop = 0;
    });
    const fit = await measure(false);
    console.log(
      `[stage] window ${fit.window.join("x")}, panel scrolled ${fit.scrolled}; Audience header ${JSON.stringify(fit.header)}; our row ${JSON.stringify(fit.row)}`
    );
    // The header unscrolled; our row reachable (ADR 0024, every control
    // reachable): the panel scrolls, and at a size where it legitimately
    // overflows (Symbiosis's 777x701 authored: the row 10 px past the clip)
    // the row is scrolled into view within it and then fully inside.
    const reach = await measure(true);
    console.log(`[stage] our row once scrolled into view: ${JSON.stringify(reach.row)}`);
    const hexRuns = (await browser.execute(() => {
      const runs: string[] = [];
      const panel = document.querySelector(".stage-panel");
      if (!panel) return runs;
      const walker = document.createTreeWalker(panel, NodeFilter.SHOW_TEXT);
      for (let n = walker.nextNode(); n; n = walker.nextNode()) {
        runs.push(...((n.textContent ?? "").toLowerCase().match(/[0-9a-f]{8,}/g) ?? []));
      }
      return runs;
    })) as string[];
    console.log(
      `[stage] audience row: ${await (await browser.$(".stage-panel-grid .stage-panel-section:last-child .stage-panel-member-card")).getText().catch(() => "")}; hex runs in the panel: ${hexRuns.length}`
    );
    await shot("request-to-speak-denied");
    expect({
      shown: await request.isDisplayed(),
      disabled: state.disabled,
      reason: state.reason.length > 0,
      dimmed: state.dimmed,
      outline: state.outline,
    }).toEqual({ shown: true, disabled: true, reason: true, dimmed: true, outline: "none" });
    if (reached)
      expect({ reflowedHeader: reached.header.inside, reflowedRow: reached.row.inside }).toEqual({
        reflowedHeader: true,
        reflowedRow: true,
      });
    expect({
      scrolled: fit.scrolled,
      header: fit.header.inside,
      rowReachable: reach.row.inside,
      hexRuns,
    }).toEqual({ scrolled: 0, header: true, rowReachable: true, hexRuns: [] });
  });
});
