import { browser, expect } from "@wdio/globals";
import { shown } from "../../../walk/helpers.ts";
import { type Peer, startFleet, stopFleet } from "../../fleet.ts";
import { createIdentity, newUser } from "../../journeys.ts";
import { shot } from "../../shots.ts";
import { openSkinWindows, type SkinWindow } from "../../skin_windows.ts";
import { befriendFleet } from "../../social.ts";
import {
  nativeWayland,
  servedMode,
  sizeWindow,
  skinLayoutShown,
  treeLimits,
} from "../../windows.ts";

/**
 * What the compact layout (`.skin-reflow`) gets wrong, run in the page: its
 * frame edge, decorative nodes drawn, horizontal overflow, an icon over 48
 * px, a control under 24 x 24 (ADR 0024, WCAG 2.5.8), a Text control without
 * words or whose words wrap, an Icon that draws nothing, and a clipped Send.
 */
function compactFaults(): string[] {
  const root = document.querySelector<HTMLElement>(".skin-reflow");
  if (!root) return ["Missing compact layout"];
  const result: string[] = [];
  const seen = (el: Element): boolean => el.checkVisibility({ checkVisibilityCSS: true });
  const id = (el: Element): string => (el as HTMLElement).dataset.skinNode ?? el.className;
  if (getComputedStyle(root).borderTopWidth !== "1px") result.push("Missing frame edge");
  if (root.querySelector("[data-reflow-show=none]")) result.push("Rendered decorative nodes");
  const rows = root.querySelectorAll(".group-chat-header, .chat-peer-status");
  const overflow = [root, ...rows].filter(
    (element) => element.scrollWidth > element.clientWidth + 1
  );
  result.push(...overflow.map((element) => `Horizontal overflow in ${element.className}`));
  const icons = Array.from(root.querySelectorAll("[data-reflow-art]"));
  if (
    icons.some((icon) => {
      const style = getComputedStyle(icon);
      const width = Number.parseFloat(style.getPropertyValue("--reflow-art-w"));
      const height = Number.parseFloat(style.getPropertyValue("--reflow-art-h"));
      return Math.max(width, height) > 48;
    })
  )
    result.push("Oversized icon");
  // Every control the flow draws (not a mounted app view) is a 24 x 24
  // target at least (ADR 0024, WCAG 2.5.8).
  for (const el of Array.from(root.querySelectorAll("[data-skin-on]"))) {
    if (!seen(el) || el.closest("[data-reflow-show=mount]")) continue;
    const r = el.getBoundingClientRect();
    if (r.width < 23.5 || r.height < 23.5)
      result.push(`Small target ${id(el)} ${Math.round(r.width)}x${Math.round(r.height)}`);
  }
  for (const el of Array.from(root.querySelectorAll("[data-reflow-show=text]"))) {
    if (!seen(el)) continue;
    // A Text control shows its words, on one line: items wrap, words don't.
    const words = el.querySelector(".skin-reflow-label, .skin-node-label-text");
    if (!words || !(words.textContent ?? "").trim()) {
      result.push(`Empty text control ${id(el)}`);
      continue;
    }
    const range = document.createRange();
    range.selectNodeContents(words);
    const lines = new Set(Array.from(range.getClientRects()).map((r) => Math.round(r.top)));
    if (lines.size > 1) result.push(`Wrapped words in ${id(el)}`);
  }
  for (const el of Array.from(root.querySelectorAll("[data-reflow-show=icon]"))) {
    if (!seen(el)) continue;
    // An Icon draws its art or the Host's glyph: never an empty box.
    const art = getComputedStyle(el).backgroundImage;
    if ((!art || art === "none") && !el.querySelector("svg")) result.push(`Empty icon ${id(el)}`);
  }

  const send = root.querySelector(".message-input-send-label");
  if (!send) return result;
  const text = document.createRange();
  text.selectNodeContents(send);
  if (text.getClientRects().length !== 1 || getComputedStyle(send).clipPath !== "none") {
    result.push("Send label is clipped or wraps");
  }
  return result;
}

describe("compact skin layout", function () {
  this.timeout(600_000);
  let peers: Peer[] = [];
  let windows: SkinWindow[] = [];

  before(async () => {
    const user = { ...newUser("reflow-fit"), displayName: "Ari" };
    await createIdentity(browser, user);
    peers = await startFleet(["Cara", "Dan"]);
    await befriendFleet(browser, user, peers);
    windows = await openSkinWindows(browser, user, {
      group: "Reflow group",
      community: "Reflow community",
    });
  });

  after(async () => {
    await stopFleet(peers);
  });

  // Linux skc37: the reflowed community window stacked its sidebar, channel
  // and members in one column at 777 x 689. Wide enough for the three, a
  // reflowed community keeps them side by side; it stacks only when narrow
  // (the first test's 220 px).
  it("keeps the community's three panes side by side in a wide reflowed window", async () => {
    if (nativeWayland(browser)) {
      console.log("[reflow-fit] native Wayland: the spec cannot size the window; checked on X11");
      return;
    }
    const community = windows.find((w) => w.label === "community");
    if (!community) throw new Error("no community window");
    await browser.switchToWindow(community.handle);
    await shown(browser, ".community-list .community-item-selected");
    const limits = await treeLimits(browser);
    if (!limits) throw new Error("the community window has no skin tree");
    // Wide, but below the pack's minimum height: reflowed.
    await sizeWindow(browser, { width: 777, height: Math.max(320, limits.min.height - 40) });
    await skinLayoutShown(browser, "reflowed", "community at 777 px, below its minimum height");
    const panes = (await browser.execute(() => {
      const box = (sel: string) => {
        const el = document.querySelector(`.skin-reflow ${sel}`);
        if (!el?.checkVisibility()) return null;
        const r = el.getBoundingClientRect();
        return { left: Math.round(r.left), right: Math.round(r.right), top: Math.round(r.top) };
      };
      return {
        sidebar: box(".community-sidebar"),
        main: box(".community-main"),
        members: box(".member-sidebar"),
      };
    })) as Record<string, { left: number; right: number; top: number } | null>;
    await shot("community-wide-reflowed");
    const { sidebar, main, members } = panes;
    expect(sidebar && main && members).toBeTruthy();
    if (!sidebar || !main || !members) return;
    // Side by side: one row, left to right.
    expect(sidebar.right).toBeLessThanOrEqual(main.left + 1);
    expect(main.right).toBeLessThanOrEqual(members.left + 1);
    expect(Math.abs(sidebar.top - main.top)).toBeLessThanOrEqual(1);
    expect(Math.abs(members.top - main.top)).toBeLessThanOrEqual(1);
  });

  it("lays each window as its size asks, and a reflowed window's controls fit", async () => {
    let laid = 0;
    let reflowed = 0;
    for (const window of windows) {
      await browser.switchToWindow(window.handle);
      if (window.label === "community") {
        await shown(browser, ".community-list .community-item-selected");
      }
      const limits = await treeLimits(browser);
      if (!limits) throw new Error(`${window.label} has no skin tree`);
      // Squeezed below the pack's minimum where the spec can size the
      // window; native Wayland keeps the size the window holds (xdg-shell).
      if (!nativeWayland(browser)) {
        await sizeWindow(browser, { width: Math.min(220, limits.min.width - 1), height: 320 });
      }
      // The layout the window's size asks for (ADR 0024), on every display.
      const size = (await browser.execute(() => ({
        width: globalThis.innerWidth,
        height: globalThis.innerHeight,
      }))) as { width: number; height: number };
      const mode = await servedMode(browser, size);
      if (!mode) throw new Error(`${window.label} serves no skin tree`);
      await skinLayoutShown(browser, mode.want, `${window.label}: ${mode.why}`);
      laid++;
      if (mode.want !== "reflowed") {
        console.log(
          `[reflow-fit] ${window.label}: ${size.width}x${size.height} lays authored (${mode.why}); the reflow checks need a size below the minimum`
        );
        continue;
      }
      reflowed++;
      const faults = await browser.execute(compactFaults);
      await shot(`${window.label}-compact`);
      expect(faults).toEqual([]);
    }
    // Every window laid as its size asks; where the spec sizes windows, each
    // was checked reflowed. Nothing passes unchecked.
    expect(laid).toBe(windows.length);
    if (!nativeWayland(browser)) expect(reflowed).toBe(windows.length);
  });
});
