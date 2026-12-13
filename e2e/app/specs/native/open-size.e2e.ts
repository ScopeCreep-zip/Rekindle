// Plan E7.14 and WL2 (2026-11-20): wdio.native.conf.ts checks each window's
// requested opening size on the session's own display. The XWayland
// companion in wdio.conf.ts runs these journeys for keyboard focus.
// Framed windows
// use the default skin's preferred dimensions within its served limits.
// This is the size a user gets: on Wayland a client cannot resize itself
// (xdg-shell), so the opening size, and what the compositor grants on
// maximize, are the only sizes there are until the user drags.
//
// It guards WL2: on GTK Wayland every undecorated window opened taller than
// built, by the titlebar height GTK allocated before tao turned decorations
// off and set an empty CSD titlebar (tao issue #929; tao 0.37.1
// platform_impl/linux/window.rs:110 then 192-196; COSMIC measured the login
// window at 380×517 for 380×480). WL2 is fixed (round 8): on native Wayland
// at ddfc1e70b every window opens at its built size. The native run asserts
// exact viewport equality for every window.
//
// On native Wayland each window is also maximized (xdg_toplevel
// set_maximized: the compositor's size is binding) and checked there. Such
// a window is on screen, where the real pointer may hover it, so the checks
// of what is rendered are left out (geometry.ts `onScreen`). The call window
// is not opened: it asks for the camera and microphone.

import { readFileSync } from "node:fs";
import path from "node:path";
import { browser, expect } from "@wdio/globals";
import { NET_WAIT_MS, byText, press, shown, switchTo, waitForHandle, waitUntil } from "../../../walk/helpers.ts";
import { BUDDY, LOGIN as LOGIN_LABEL, SETTINGS, openSettings } from "../../../walk/nav.ts";
import { type Peer, startFleet, stopFleet } from "../../fleet.ts";
import { checkGeometry } from "../../geometry.ts";
import { auditFocus } from "../../geometry-focus.ts";
import { OVERLAYS } from "../../geometry-page.ts";
import { createCommunity, createIdentity, friendRow, friendsView, newUser, openChat, openCommunity, type User } from "../../journeys.ts";
import { BUILTIN_DIR, members } from "../../skin-pack.ts";
import { befriendFleet } from "../../social.ts";
import { BUDDY_LIST, CHAT_DM, COMMUNITY, LOGIN, PROFILE, SETTINGS_PROFILE, SKIN_EDITOR, type Size, type WindowCase } from "../../window_cases.ts";
import { shotOf } from "../../shots.ts";
import { nativeWayland, requestedDisplay, spacingOf, treeLimits } from "../../windows.ts";

type Frame = "main" | "chat";

const pack = path.join(BUILTIN_DIR, "symbiosis.rkskin");
const manifest = members(readFileSync(pack), pack).get("manifest.json");
if (!manifest) throw new Error(`${pack}: missing manifest.json`);
const defaults = (JSON.parse(manifest.toString("utf8")) as {
  windows: Record<Frame, { sizeHints?: { defaultWidth?: number; defaultHeight?: number } }>;
}).windows;

/** The community frame is composed from the pack's chat frame. */
async function openingSize(w: WindowCase, frame: Frame): Promise<Size> {
  let limits: Awaited<ReturnType<typeof treeLimits>>;
  await waitUntil(async () => {
    limits = await treeLimits(browser);
    return limits !== undefined;
  }, NET_WAIT_MS, `${w.name}: the default skin did not serve its frame`);
  if (!limits) throw new Error(`${w.name}: missing frame dimensions`);
  const { min, max } = limits;
  const hints = defaults[frame].sizeHints;
  return {
    width: Math.min(Math.max(hints?.defaultWidth ?? w.def.width, min.width), max.width ?? Infinity),
    height: Math.min(Math.max(hints?.defaultHeight ?? w.def.height, min.height), max.height ?? Infinity),
  };
}

/** Native checks opening size and Wayland maximize. The companion checks focus. */
async function auditOpenedWindow(w: WindowCase, frame?: Frame): Promise<void> {
  const wanted = frame ? await openingSize(w, frame) : w.def;
  const { viewport, workArea } = await browser.execute(() => ({
    viewport: { width: window.innerWidth, height: window.innerHeight },
    workArea: { width: screen.availWidth, height: screen.availHeight },
  }));
  const companion = requestedDisplay(browser) === "x11";
  if (companion) {
    const outer = await browser.getWindowRect();
    console.log(`[open-size] ${w.name}: XWayland focus companion; opening size asserted by wdio.native.conf.ts; ${JSON.stringify({ wanted, viewport, outer, workArea })}`);
  } else {
    console.log(`[open-size] ${w.name}: native size assertion; ${JSON.stringify({ wanted, viewport })}`);
    expect(viewport).toEqual(wanted);
  }
  await shotOf(browser, `${w.name}-opened`);
  const menuShot = w === BUDDY_LIST ? "buddy-list-keyboard-focus" : undefined;
  if (nativeWayland(browser)) {
    await browser.maximizeWindow();
    await shotOf(browser, `${w.name}-maximized`);
    const found = await checkGeometry(browser, ".app-frame", {
      spacing: {
        authored: spacingOf(w, "authored", false),
        reflowed: spacingOf(w, "reflowed", false),
        unframed: spacingOf(w, undefined, false),
      },
      panes: w.panes ?? [],
      overlapAllow: w.overlapAllow,
      onScreen: true,
      focus: { menuShot },
      allowFocusRefusal: true,
    });
    expect(found).toEqual({});
  } else {
    const focus = await auditFocus(browser, ".app-frame", OVERLAYS, { menuShot });
    if (focus.status !== "measured") throw new Error(focus.reason);
    expect(focus.findings).toEqual([]);
    if (menuShot) expect(focus.menu).toBeDefined();
  }
}

describe("native opening size and companion keyboard focus", function () {
  this.timeout(600_000);
  const me: User = newUser("opensize");
  let peers: Peer[] = [];

  after(async () => {
    await stopFleet(peers);
  });

  it("login window, on first run", async () => {
    await switchTo(browser, LOGIN_LABEL);
    await auditOpenedWindow(LOGIN);
  });

  it("buddy list", async () => {
    await createIdentity(browser, me);
    await switchTo(browser, BUDDY);
    await auditOpenedWindow(BUDDY_LIST, "main");
  });

  it("settings", async () => {
    await openSettings(browser, "Profile");
    await auditOpenedWindow(SETTINGS_PROFILE);
  });

  it("skin editor", async () => {
    await switchTo(browser, SETTINGS);
    await (await byText(browser, ".form-tab", "Appearance")).click();
    const before = await browser.getWindowHandles();
    await (await byText(browser, "button.form-btn-secondary", "Edit a skin")).click();
    await browser.switchToWindow(await waitForHandle(browser, (h) => h === "skin-editor" && !before.includes(h), NET_WAIT_MS));
    await shown(browser, ".skin-pair", NET_WAIT_MS);
    await auditOpenedWindow(SKIN_EDITOR);
  });

  it("community window", async () => {
    await createCommunity(browser, me, "Open Size");
    await openCommunity(browser, "Open Size");
    await auditOpenedWindow(COMMUNITY, "chat");
  });

  it("1:1 chat window", async () => {
    await switchTo(browser, BUDDY);
    await friendsView(browser);
    peers = await startFleet(["PeerOne"]);
    await befriendFleet(browser, me, peers);
    await openChat(browser, peers[0].displayName);
    await auditOpenedWindow(CHAT_DM, "chat");
  });

  it("a friend's profile window", async () => {
    const row = await friendRow(browser, peers[0].displayName);
    await browser.execute((node: HTMLElement) => {
      const r = node.getBoundingClientRect();
      node.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, button: 2, clientX: r.x + 5, clientY: r.y + 5 }));
    }, row as unknown as HTMLElement);
    await press(browser, await byText(browser, ".context-menu-item", "View Profile"));
    await browser.switchToWindow(await waitForHandle(browser, (h) => h.startsWith("profile-")));
    await shown(browser, ".profile-actions");
    await auditOpenedWindow(PROFILE);
  });
});
