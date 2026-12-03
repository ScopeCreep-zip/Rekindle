// Cosmicedge (skc46t, ADR 0024): a skinned window announces the skin's body
// as its window geometry, so the compositor's outline (COSMIC's active hint)
// and shadow wrap the body, and art painted past it (Symbiosis's side tab)
// sits outside them as a shadow does. GDK publishes it as the root's shadow
// width: `xdg_surface.set_window_geometry` on Wayland, `_GTK_FRAME_EXTENTS`
// on X11. The app logs each tuple it publishes ("window geometry
// published", label and numbers only); this spec reads what reached the
// protocol and checks the two agree, and that the tuple is the body's:
// a reflowed window (the whole canvas is the body) announces only the
// root's margin round the webview; an authored one also its layout's
// outsets, so a pack with outsets announces more than a reflowed one.
//
// Native Wayland needs the run started with WAYLAND_DEBUG=client (the app
// inherits it and its stderr is the worker log). X11 needs xprop. Where
// neither is available the check says so and skips. Linux only.

import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import path from "node:path";
import { browser, expect } from "@wdio/globals";
import { switchTo } from "../../../walk/helpers.ts";
import { OUT_DIR as WALK_LOGS } from "../../../walk/launch.ts";
import { BUDDY } from "../../../walk/nav.ts";
import { createIdentity, newUser, type User } from "../../journeys.ts";
import { nativeWayland, sizeWindow, skinLayoutOf, treeLimits } from "../../windows.ts";

/** One tuple the app published: margins (left, right, top, bottom) and the root, logical px. */
interface Published {
  label: string;
  margins: [number, number, number, number];
  root: [number, number];
  scale: number;
}

const PUBLISHED =
  /window geometry published label="?([^"\s]+)"? left=(\d+) right=(\d+) top=(\d+) bottom=(\d+) root_width=(\d+) root_height=(\d+) scale=(\d+)/;
// libwayland names an object `xdg_surface@N` (to 1.22) or `xdg_surface#N` (1.26, skc47t).
const WL_GEOMETRY = /xdg_surface[@#]\d+\.set_window_geometry\((-?\d+), (-?\d+), (\d+), (\d+)\)/g;

/** This worker's app log. */
function appLog(): string {
  const worker = process.env.WDIO_WORKER_ID;
  if (!worker || !/^\d+-\d+$/.test(worker))
    throw new Error("The native run did not name its app log");
  return readFileSync(path.join(WALK_LOGS, `wdio-${worker}.log`), "utf8");
}

/** Every tuple the app published for `label`, in order. */
function allPublished(label: string): Published[] {
  const out: Published[] = [];
  for (const line of appLog().split("\n")) {
    const m = PUBLISHED.exec(line);
    if (m?.[1] !== label) continue;
    const n = m.slice(2).map(Number);
    out.push({ label, margins: [n[0], n[1], n[2], n[3]], root: [n[4], n[5]], scale: n[6] });
  }
  return out;
}

/** The last tuple the app published for `label`. */
function lastPublished(label: string): Published | undefined {
  const all = allPublished(label);
  return all[all.length - 1];
}

async function viewport(): Promise<{ width: number; height: number }> {
  return browser.execute(() => ({ width: window.innerWidth, height: window.innerHeight }));
}

/** The X11 windows' `_GTK_FRAME_EXTENTS` (left, right, top, bottom, device px) by title. */
function frameExtents(title: string): number[] | undefined {
  const ids =
    execFileSync("xprop", ["-root", "_NET_CLIENT_LIST"], { encoding: "utf8" }).match(
      /0x[0-9a-f]+/gi
    ) ?? [];
  for (const id of ids) {
    const props = execFileSync("xprop", ["-id", id, "WM_NAME", "_GTK_FRAME_EXTENTS"], {
      encoding: "utf8",
    });
    if (!props.includes(`"${title}"`)) continue;
    const m = /_GTK_FRAME_EXTENTS\(CARDINAL\) = (\d+), (\d+), (\d+), (\d+)/.exec(props);
    return m ? m.slice(1).map(Number) : [0, 0, 0, 0];
  }
  return undefined;
}

function hasXprop(): boolean {
  try {
    execFileSync("xprop", ["-version"], { stdio: "ignore" });
    return true;
  } catch {
    return false;
  }
}

describe("a skinned window announces its skin's body as its geometry", function () {
  this.timeout(600_000);
  const me: User = newUser("geometry");

  before(async () => {
    await createIdentity(browser, me);
    await switchTo(browser, BUDDY);
  });

  it("the buddy list's published geometry reached the protocol, and is its body's", async function () {
    if (process.platform !== "linux") {
      console.log("[skip] window geometry is a Linux compositor contract (GDK shadow width)");
      this.skip();
    }
    const mode = await skinLayoutOf(browser);
    const published = lastPublished(BUDDY);
    console.log(`[geometry] buddy list lays ${mode}; published ${JSON.stringify(published)}`);
    expect(published).toBeDefined();
    if (!published) return;
    const [left, right, top, bottom] = published.margins;
    if (nativeWayland(browser)) {
      if (process.env.WAYLAND_DEBUG !== "client") {
        console.log(
          "[skip] native Wayland: start the run with WAYLAND_DEBUG=client to read set_window_geometry"
        );
        this.skip();
      }
      const want = [left, top, published.root[0] - left - right, published.root[1] - top - bottom];
      const sent = [...appLog().matchAll(WL_GEOMETRY)].map((m) => m.slice(1, 5).map(Number));
      console.log(
        `[geometry] wayland wants ${JSON.stringify(want)}; last sent ${JSON.stringify(sent.slice(-4))}`
      );
      expect(sent.some((g) => g.every((v, i) => v === want[i]))).toBe(true);
    } else {
      if (!hasXprop()) {
        console.log("[skip] X11: xprop is not installed");
        this.skip();
      }
      const extents = frameExtents(await browser.getTitle());
      console.log(`[geometry] x11 _GTK_FRAME_EXTENTS ${JSON.stringify(extents)}`);
      const device = [left, right, top, bottom].map((v) => v * published.scale);
      expect(extents).toEqual(device);
    }
  });

  // skc47t (X11): announcing the room round the webview as frame extents shrank a sized
  // window (220 asked, 207 laid) and a resize stepped the right extent 13, 39, 65, 91, 117.
  // The margins are now the body's room in a settled canvas only: a size asked is the
  // viewport laid, with margins or without, and a sweep announces nothing but its modes'
  // own tuples.
  it("a size asked is the viewport laid, margins announced or not, and a sweep settles", async function () {
    if (process.platform !== "linux") {
      console.log("[skip] window geometry is a Linux compositor contract (GDK shadow width)");
      this.skip();
    }
    const limits = await treeLimits(browser);
    expect(limits).toBeDefined();
    if (!limits) return;
    const authored = { width: limits.min.width + 24, height: limits.min.height + 36 };
    const reflowed = {
      width: Math.max(160, limits.min.width - 40),
      height: Math.max(200, limits.min.height - 60),
    };
    const before = allPublished(BUDDY).length;
    const tuples = new Map<string, string>();
    for (const [name, size] of [
      ["authored", authored],
      ["reflowed", reflowed],
      ["authored again", authored],
    ] as const) {
      await sizeWindow(browser, size);
      await browser.pause(400);
      const laid = await viewport();
      const mode = await skinLayoutOf(browser);
      const last = lastPublished(BUDDY);
      console.log(
        `[geometry] ${name}: asked ${JSON.stringify(size)} laid ${JSON.stringify(laid)} ${mode}; published ${JSON.stringify(last?.margins)}`
      );
      expect(laid).toEqual(size);
      if (last) tuples.set(mode ?? name, JSON.stringify(last.margins));
      if (mode === "reflowed") expect(last?.margins).toEqual([0, 0, 0, 0]);
    }
    // Every tuple the sweep announced is one of the settled modes' own: no growing extent.
    const settled = new Set([...tuples.values(), JSON.stringify([0, 0, 0, 0])]);
    const sweep = allPublished(BUDDY)
      .slice(before)
      .map((p) => JSON.stringify(p.margins));
    console.log(
      `[geometry] sweep published ${JSON.stringify(sweep)}; settled ${JSON.stringify([...settled])}`
    );
    expect(sweep.filter((t) => !settled.has(t))).toEqual([]);
  });
});
