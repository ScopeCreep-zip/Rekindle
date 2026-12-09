// The nodes that show Xfire's mark, and whether a window draws the Rekindle
// mark on each (owner ruling 2026-11-23, plan BR; CLAUDE.md "1:1 Xfire look,
// Rekindle brand"). A pack reuses its mark under other names: Xfire
// Classic's chat and community title bars lay `TheChatX` and
// `TheChatXCover` from the buddy list's `TheX` and `TheXCover`
// (`xfirechatwindow.xml:12-17`), each node's art in a file of its own. So a
// node shows the mark when it is a logo or one of Xfire's mark decor (as
// rekindle-skin's `brand::branded`), or when it paints an image whose bytes
// are one of those nodes' images, read from the built-in's own package.

import { readFileSync } from "node:fs";
import path from "node:path";
import { browser } from "@wdio/globals";
import { press, sleep, WAIT_MS, waitUntil } from "../walk/helpers.ts";
import { imageDigest } from "./brand_digest.ts";
import { inspectFrameBrand } from "./brand_probe.ts";
import { voiceControlFindings, voiceControls } from "./chat_call_controls.ts";
import { infoviewFindings } from "./infoview_checks.ts";
import { painted } from "./painted.ts";
import { shot } from "./shots.ts";
import { ACCESSIBLE_VARIANT, BUILTIN_DIR, members } from "./skin-pack.ts";

/** Xfire's mark decor by name (rekindle-skin `brand.rs` `XFIRE_DECOR`). */
const XFIRE_DECOR = ["thex", "thexcover", "infologo", "logo2"];

type Pieces = Record<string, { image: string }>;
interface PackNode {
  id: string;
  role?: { kind?: string };
  art?: { normal?: Pieces; states?: Record<string, Pieces> };
  children?: PackNode[];
}
type Tree = { root?: PackNode[] };
type Layout = {
  tree?: Tree;
  title?: { parts?: { role: string; image?: string }[] };
  popups?: Record<string, { tree?: Tree }>;
};
interface PackManifest {
  windows?: Record<string, Layout>;
}

function flat(nodes: PackNode[]): PackNode[] {
  return nodes.flatMap((n) => [n, ...flat(n.children ?? [])]);
}

/** The images `n`'s art paints, in every state. */
function images(n: PackNode): string[] {
  const sets = [n.art?.normal ?? {}, ...Object.values(n.art?.states ?? {})];
  return sets.flatMap((s) => Object.values(s).map((p) => p.image));
}

function readPack(file: string) {
  const entry = `${file === ACCESSIBLE_VARIANT.file ? ACCESSIBLE_VARIANT.after : file}.rkskin`;
  const zip = members(readFileSync(path.join(BUILTIN_DIR, entry)), entry);
  const bytes = zip.get("manifest.json");
  if (!bytes) throw new Error(`${entry}: no manifest.json`);
  const manifest = JSON.parse(bytes.toString("utf8")) as PackManifest;
  return { zip, layouts: manifest.windows ?? {}, windows: Object.values(manifest.windows ?? {}) };
}

export function packPopupNames(file: string): string[] {
  const { windows } = readPack(file);
  return [...new Set(windows.flatMap((w) => Object.keys(w.popups ?? {})))];
}

/** The pack's original logo images, including byte-identical art under other paths. */
export function packBrand(file: string) {
  const { zip, windows, layouts } = readPack(file);
  const roots = (tree?: Tree) => flat(tree?.root ?? []);
  const all = windows.flatMap((w) =>
    [w.tree, ...Object.values(w.popups ?? {}).map((p) => p.tree)].flatMap(roots)
  );
  const named = (n: PackNode): boolean =>
    n.role?.kind === "logo" || XFIRE_DECOR.includes(n.id.toLowerCase());
  const marks = all
    .filter(named)
    .flatMap(images)
    .flatMap((p) => zip.get(p) ?? []);
  const paintsMark = (n: PackNode): boolean =>
    images(n).some((p) => {
      const b = zip.get(p);
      return b !== undefined && marks.some((m) => m.equals(b));
    });
  const ids = (tree?: Tree) =>
    roots(tree)
      .filter((n) => named(n) || paintsMark(n))
      .map((n) => n.id);
  const strip = windows.flatMap((w) =>
    (w.title?.parts ?? []).flatMap((p) => (p.role === "logo" && p.image ? [p.image] : []))
  );
  const digest = (name: string): string => {
    const bytes = zip.get(name);
    if (!bytes) throw new Error(`${file}: missing original brand image ${name}`);
    return imageDigest(bytes);
  };
  const forbidden = [...new Set([...marks.map(imageDigest), ...strip.map(digest)])];
  const nodes = [...new Set(all.filter((n) => named(n) || paintsMark(n)).map((n) => n.id))];
  const treeFor = (frame: string, popup?: string) => {
    // compose::source takes the chat frame first, then the buddy list.
    const layout =
      layouts[frame] ?? (frame === "community" ? (layouts.chat ?? layouts.main) : undefined);
    return popup ? layout?.popups?.[popup]?.tree : layout?.tree;
  };
  return {
    nodes,
    expected: (frame: string, popup?: string) => ids(treeFor(frame, popup)),
    titleStrip: (frame: string) =>
      layouts[frame]?.title?.parts?.some((p) => p.role === "logo") === true,
    forbiddenIn: (frame: string, popup?: string) => {
      const root = roots(treeFor(frame, popup));
      // The built-in projection's brand_baked pass fills two source pieces.
      // These pieces are judged in the tree where they underlie a logo:
      // Symbiosis also uses the InfoBar corner in chat, away from the mark.
      const baked = root.flatMap((n) => {
        if (n.id === "InfoBar" && roots({ root: n.children }).some(named))
          return n.art?.normal?.topLeft?.image ?? [];
        if (n.id === "XfireTopRow" && root.some((node) => node.id === "InfoLogo"))
          return n.art?.normal?.topRight?.image ?? [];
        return [];
      });
      return [...forbidden, ...baked.map(digest)];
    },
  };
}

export function markNodes(file: string): string[] {
  return packBrand(file).nodes;
}

export type PackBrand = ReturnType<typeof packBrand>;

/** Checks the whole current webview, even when it uses the app's own frame. */
export async function windowBrandFindings(
  brand: PackBrand,
  { popupOwner, scope = "body" }: { popupOwner?: string; scope?: string } = {}
): Promise<string[]> {
  const frame = await browser.execute(() => {
    const root = document.querySelector(".app-frame");
    return {
      name: root?.getAttribute("data-skin-frame") ?? "",
      mode: root?.getAttribute("data-skin-layout"),
      popup: root?.getAttribute("data-skin-popup") ?? undefined,
      strip: root?.getAttribute("data-skin-window") ?? "",
      tree: document.querySelector(".skin-tree, .skin-reflow") !== null,
    };
  });
  const ownFrame = popupOwner ?? frame.name;
  const expected = scope === "body" ? brand.expected(ownFrame, frame.popup) : [];
  const { reflow, urls } =
    scope === "body" && (ownFrame || frame.popup)
      ? await browser.execute(
          async (owner, popup) => {
            type Node = {
              triggers?: { run: { kind: string; arg?: { url?: string } } }[];
              children?: Node[];
            };
            type Shell = {
              window: string;
              popup?: { name: string };
              root: Node[];
              reflow?: { nodes: { id: string; section: string; show: string }[] };
            };
            const { __TAURI_INTERNALS__: tauri } = window as unknown as {
              __TAURI_INTERNALS__: {
                invoke(cmd: string, args: unknown): Promise<{ value: { shells: Shell[] } }>;
              };
            };
            const { value } = await tauri.invoke("get_skin", { id: null });
            const shell = value.shells?.find(
              (item) => item.window === owner && (item.popup?.name ?? null) === popup
            );
            const links = (nodes: Node[]): string[] =>
              nodes.flatMap((node) => [
                ...(node.triggers ?? []).flatMap(({ run }) =>
                  run.kind === "launchUrl" && run.arg?.url && /xfire/i.test(run.arg.url)
                    ? [run.arg.url]
                    : []
                ),
                ...links(node.children ?? []),
              ]);
            return {
              urls: links(shell?.root ?? []),
              reflow:
                shell?.reflow?.nodes
                  .filter((node) => node.section !== "frame" && node.show === "icon")
                  .map((node) => node.id) ?? [],
            };
          },
          ownFrame,
          frame.popup ?? null
        )
      : { reflow: [], urls: [] };
  const { findings, glyphs } = await browser.execute(
    inspectFrameBrand,
    frame.mode === "reflowed" ? brand.nodes.filter((id) => reflow.includes(id)) : brand.nodes,
    brand.forbiddenIn(ownFrame, frame.popup),
    scope,
    {
      nodes: frame.mode === "reflowed" ? expected.filter((id) => reflow.includes(id)) : expected,
      titleStrip: scope === "body" && !frame.tree && brand.titleStrip(frame.strip),
    }
  );
  if (scope === "body") findings.push(...urls.map(() => "skin link points to the legacy site"));
  // Use a unique test attribute for the existing single-element pixel probe.
  // Keep its assignment outside the captured window's appearance.
  for (const index of glyphs) {
    await browser.execute((i) => {
      document.querySelectorAll(".skin-node-glyph-brand")[i]?.setAttribute("data-brand-probe", "");
    }, index);
    try {
      const ink = await painted(browser, "[data-brand-probe]");
      if (ink.changed === 0) findings.push(`Rekindle glyph ${index + 1} paints no visible ink`);
    } finally {
      await browser.execute(() =>
        document.querySelector("[data-brand-probe]")?.removeAttribute("data-brand-probe")
      );
    }
  }
  return findings;
}

/**
 * The nodes `ids` (and every logo) the current window draws, authored or
 * reflowed, that do not draw the Rekindle mark in their box: each must hold
 * a visible brand glyph (`.skin-node-glyph-brand`) inside its own box and
 * paint no skin art, or sit inside a node that does and draw neither art
 * nor a second mark; and the title strip's logo, where shown, draws the mark
 * over no pack art.
 */
export async function marksUnbranded(ids: string[]): Promise<string[]> {
  return (await browser.execute((want: string[]) => {
    const nodes = Array.from(
      document.querySelectorAll<HTMLElement>(":is(.skin-tree, .skin-reflow) [data-skin-node]")
    ).filter((el) => el.dataset.skinRole === "logo" || want.includes(el.dataset.skinNode ?? ""));
    const skinArt = (el: Element): string => {
      const cs = getComputedStyle(el);
      return [cs.backgroundImage, cs.borderImageSource]
        .filter((v) => v.includes("skin://") || v.includes("skin.localhost"))
        .join(" ");
    };
    const out: string[] = nodes.flatMap((el) => {
      if (!el.checkVisibility()) return [];
      const id = el.dataset.skinNode ?? "?";
      // Inside a branded node (Classic's TheX in its XfireLogo, TheChatXCover
      // in TheChatX): the ancestor's mark covers it, so it draws neither its
      // own mark nor any art of its own.
      const branded = el.parentElement?.closest<HTMLElement>(
        "[data-skin-node]:has(> .skin-node-label .skin-node-glyph-brand)"
      );
      const art = skinArt(el);
      if (branded) {
        const own = el.querySelector(":scope > .skin-node-label .skin-node-glyph-brand");
        const under = branded.dataset.skinNode ?? "?";
        if (own) return [`${id} draws a second mark inside ${under}`];
        return art ? [`${id} draws ${art.slice(0, 80)} inside ${under}`] : [];
      }
      if (art) return [`${id} paints the pack's art ${art.slice(0, 80)}`];
      const mark = el.querySelector<SVGElement>(":scope > .skin-node-label .skin-node-glyph-brand");
      if (!mark?.checkVisibility()) return [`${id} draws no Rekindle mark`];
      const n = el.getBoundingClientRect();
      const m = mark.getBoundingClientRect();
      const inside =
        m.width > 0 &&
        m.height > 0 &&
        m.left >= n.left - 0.5 &&
        m.top >= n.top - 0.5 &&
        m.right <= n.right + 0.5 &&
        m.bottom <= n.bottom + 0.5;
      return inside ? [] : [`${id}'s mark lies outside its box`];
    });
    // The title strip's logo, where the skin shows one: the mark drawn inside
    // it (SkinApplied.titleLogo), and no pack art behind it.
    const strip = document.querySelector<HTMLElement>(".xfire-titlebar-logo");
    if (strip?.checkVisibility()) {
      const art = getComputedStyle(strip).backgroundImage;
      if (art && art !== "none") out.push(`the title strip's logo draws "${art.slice(0, 80)}"`);
      if (!strip.querySelector(".skin-node-glyph-brand"))
        out.push("the title strip's logo draws no Rekindle mark");
    }
    return out;
  }, ids)) as string[];
}

/** The pack popups a window's launchers open, by popup name (`data-skin-popup`), each checked once per pack. */
type Checked = Set<string>;

/** The displayed launchers (`launchPopup` presses) of the current window, by node id. */
async function launchers(): Promise<string[]> {
  return (await browser.execute(() =>
    Array.from(
      document.querySelectorAll<HTMLElement>(
        ":is(.skin-tree, .skin-reflow) [data-skin-popup-target]"
      )
    )
      .filter((el) => el.checkVisibility())
      .map((el) => el.dataset.skinNode ?? "")
      .filter((id) => id !== "")
  )) as string[];
}

const isPopup = (h: string): boolean => h.startsWith("popup-");

/**
 * Every control in the window `browser` is in that a press at its centre
 * does not reach: the topmost element there is neither it nor inside it
 * (Linux dom48b: Symbiosis's authored group chat, where the hit stack at
 * the header's Call and Leave was WindowDraggerTop). A control clipped to
 * nothing by an ancestor (a message's hover actions) or centred off the
 * window is passed over; an open menu, dialog or toast over it is not a
 * fault.
 */
export async function controlsOutOfReach(): Promise<string[]> {
  return (await browser.execute(() => {
    const out: string[] = [];
    const clippedAway = (c: Element): boolean => {
      for (let a = c.parentElement; a; a = a.parentElement) {
        const s = getComputedStyle(a);
        const r = a.getBoundingClientRect();
        const clips = s.overflowX !== "visible" || s.overflowY !== "visible";
        if (clips && (r.width === 0 || r.height === 0)) return true;
      }
      return false;
    };
    const name = (el: Element): string =>
      (el as HTMLElement).dataset.skinNode ?? (el.getAttribute("aria-label") || el.className);
    const controls = document.querySelectorAll<HTMLElement>(
      '.app-frame :is(button, input, textarea, select, [role="button"])'
    );
    for (const c of Array.from(controls)) {
      if (!c.checkVisibility({ checkVisibilityCSS: true }) || clippedAway(c)) continue;
      const r = c.getBoundingClientRect();
      const [x, y] = [r.left + r.width / 2, r.top + r.height / 2];
      if (r.width === 0 || r.height === 0) continue;
      if (x < 0 || y < 0 || x >= innerWidth || y >= innerHeight) continue;
      const top = document.elementFromPoint(x, y);
      if (!top || top === c || c.contains(top)) continue;
      if (top.closest('[role="dialog"], [role="menu"], .toast-item')) continue;
      out.push(
        `a press at ${name(c)}'s centre (${Math.round(x)}, ${Math.round(y)}) reaches ${name(top)}`
      );
    }
    return out;
  })) as string[];
}

/**
 * Fails when the window `owner` shows an operation no runner of it takes
 * (skin.actions `runShellOp`'s "has no handler in this window" toast):
 * Combat's info switch in a chat once raised one for its `groupPage`.
 */
/**
 * Every refused skin button in the current window that does not say why:
 * shown disabled (`aria-disabled`, `data-state="disabled"`), it carries the
 * Host's reason as both its description and its tooltip (plan CR1).
 */
async function unexplainedRefusals(): Promise<string[]> {
  return (await browser.execute(() =>
    Array.from(
      document.querySelectorAll<HTMLElement>(
        ':is(.skin-tree, .skin-reflow) [role="button"][aria-disabled="true"]'
      )
    )
      .filter((el) => el.checkVisibility({ checkVisibilityCSS: true }))
      .flatMap((el) => {
        const why = el.getAttribute("aria-description") ?? "";
        const ok =
          el.dataset.state === "disabled" && why.trim() !== "" && el.getAttribute("title") === why;
        return ok ? [] : [`${el.dataset.skinNode ?? el.className} is refused without its reason`];
      })
  )) as string[];
}

async function noUnhandledOps(owner: string, why: string): Promise<void> {
  await browser.switchToWindow(owner);
  await sleep(300);
  const toasts = (await browser.execute(() =>
    Array.from(document.querySelectorAll(".toast-item .toast-message"))
      .map((t) => t.textContent ?? "")
      .filter((t) => t.includes("has no handler"))
  )) as string[];
  if (toasts.length > 0) throw new Error(`${why}: ${toasts.join("; ")}`);
}

/**
 * Press the launcher `id` in the window `owner` and wait until the popup
 * set changes: the new popup's handle, or undefined when the press closed
 * one already open (a launcher toggles its popup, shell popup.rs
 * `close_if_open`).
 */
async function toggle(owner: string, id: string, why: string): Promise<string | undefined> {
  await browser.switchToWindow(owner);
  const before = (await browser.getWindowHandles()).filter(isPopup);
  await press(browser, await browser.$(`[data-skin-node="${id}"]`));
  await noUnhandledOps(owner, `${why}: pressing ${id}`);
  let opened: string | undefined;
  await waitUntil(
    async () => {
      const now = (await browser.getWindowHandles()).filter(isPopup);
      opened = now.find((h) => !before.includes(h));
      return opened !== undefined || before.some((h) => !now.includes(h));
    },
    WAIT_MS,
    `${why}: pressing ${id} opened or closed no popup`
  );
  return opened;
}

/**
 * Close the popup `name` (window `handle`) with the displayed launcher in
 * the window `owner` that targets it, as a user does, and require that
 * popup's window gone and no other opened (Linux skc40: on Wayland a
 * Classic popup outlived its close into the next pack's test). One no
 * displayed launcher closes is a finding, never closed behind the app's
 * back; `failed` (a check's own failure before the close) is named in that
 * error.
 */
async function closeByLauncher(
  owner: string,
  popup: { name: string; handle: string },
  why: string,
  failed: unknown
): Promise<void> {
  const { name, handle } = popup;
  await browser.switchToWindow(owner);
  const closer = await browser.execute(
    (target) =>
      Array.from(document.querySelectorAll<HTMLElement>("[data-skin-popup-target]")).find(
        (el) => el.checkVisibility() && el.dataset.skinPopupTarget?.split(" ").includes(target)
      )?.dataset.skinNode,
    name
  );
  if (!closer) {
    const before = failed === undefined ? "" : ` (after: ${String(failed)})`;
    throw new Error(`${why}: no displayed launcher closes the popup ${name}${before}`);
  }
  const reopened = await toggle(owner, closer, `${why} closing`);
  const after = await browser.getWindowHandles();
  if (reopened !== undefined || after.includes(handle)) {
    const left = after.filter(isPopup).join(", ");
    throw new Error(`${why}: pressing ${closer} left the popup ${name} open (popups: ${left})`);
  }
}

/**
 * Every pack popup the window `w` opens (StealthX's MENU rail and info
 * view, Combat's info skin from its chat, each pack's info view): opened by
 * pressing its displayed launcher as a user does, shot while open (a popup
 * closed by the test's end is in no end-of-test shot), its mark nodes
 * checked as `marksUnbranded` checks a window, then closed by the same
 * launcher. A popup already checked in this pack (Combat's In and Out
 * switches open one) is shot and closed, its marks not checked again; its
 * Infoview is checked once in each window that opens it (`infoview_checks`).
 */
export async function popupMarkFindings(
  w: { label: string; handle: string },
  file: string,
  marks: string[],
  checked: Checked,
  /** Each popup opened, as `<window label>:<popup name>`. */
  opened: Set<string>,
  inspect: (owner: string, name: string) => Promise<string[]>
): Promise<string[]> {
  const found: string[] = [];
  await browser.switchToWindow(w.handle);
  const chat = w.label === "chat" || w.label === "group-chat";
  const ownerFrame = await browser.execute(
    () => document.querySelector(".app-frame")?.getAttribute("data-skin-frame") ?? ""
  );
  const ownerVoice = chat ? await voiceControls(browser) : [];
  const popupVoice = new Map<string, string[]>();
  for (const id of await launchers()) {
    const why = `${file} ${w.label} ${id}`;
    await browser.switchToWindow(w.handle);
    // A launcher hidden by an earlier press (an In/Out pair) is skipped.
    if (!(await launchers()).includes(id)) continue;
    // A press that closed a popup already open opens it again.
    const popup = (await toggle(w.handle, id, why)) ?? (await toggle(w.handle, id, why));
    if (!popup) throw new Error(`${why}: the launcher closed its popup twice`);
    let name = "";
    // The popup is closed by its launcher whatever the checks found; a
    // check's own failure is raised after the close.
    let failed: unknown;
    try {
      await browser.switchToWindow(popup);
      await waitUntil(
        async () =>
          (await browser.execute(
            () =>
              !!document.querySelector(".app-frame[data-skin-popup] :is(.skin-tree, .skin-reflow)")
          )) as boolean,
        WAIT_MS,
        `${why}: the popup laid no skin tree`
      );
      name = (await browser.execute(
        () =>
          document.querySelector(".app-frame[data-skin-popup]")?.getAttribute("data-skin-popup") ??
          ""
      )) as string;
      await sleep(500);
      await shot(`${file}-${w.label}-popup-${name || id}`);
      opened.add(`${w.label}:${name}`);
      found.push(...(await inspect(ownerFrame, name)).map((f) => `${w.label} popup ${name}: ${f}`));
      if (chat) popupVoice.set(name, await voiceControls(browser));
      // Every popup's refused buttons say why (CR1), in every pack: a
      // button the Host refuses here (a popup's Send away from its
      // conversation) is shown disabled, named, and carries the Host's
      // reason as its description and its tooltip.
      for (const f of await unexplainedRefusals()) found.push(`${w.label} popup ${name}: ${f}`);
      // The Infoview in every window that opens the popup: one popup shows
      // a friend from the 1:1 chat, the group from the group chat (Linux #83).
      if (!checked.has(`infoview ${w.label}:${name}`)) {
        checked.add(`infoview ${w.label}:${name}`);
        for (const f of await infoviewFindings(why, w.label))
          found.push(`${w.label} popup ${name}: ${f}`);
      }
      if (!checked.has(name)) {
        checked.add(name);
        for (const f of await marksUnbranded(marks)) found.push(`${w.label} popup ${name}: ${f}`);
      }
    } catch (e) {
      failed = e;
    }
    await closeByLauncher(w.handle, { name, handle: popup }, why, failed);
    if (failed !== undefined) throw failed;
  }
  await browser.switchToWindow(w.handle);
  if (chat) {
    found.push(
      ...voiceControlFindings(w.label, [...ownerVoice, ...Array.from(popupVoice.values()).flat()])
    );
  }
  return found;
}

/**
 * Every popup a window's served tree launches that no launcher of that
 * window opened, as `<window label>:<popup>` (one rule for every pack: a
 * launcher whose popup never opens, StealthX's MENU in the community window
 * once, is a finding wherever it is).
 */
export async function unopenedLaunches(
  windows: { label: string; handle: string }[],
  opened: Set<string>
): Promise<string[]> {
  const out: string[] = [];
  for (const w of windows) {
    await browser.switchToWindow(w.handle);
    const names = (await browser.execute(async () => {
      const frame = document.querySelector(".app-frame[data-skin-frame]");
      const kind = frame?.getAttribute("data-skin-frame");
      if (!kind) return [];
      type Node = {
        triggers?: { run: { kind: string; arg?: { popup?: string } } }[];
        children?: Node[];
      };
      type Shell = { window: string; popup?: unknown; root: Node[] };
      const internals = (
        window as unknown as {
          __TAURI_INTERNALS__: { invoke(cmd: string, args: unknown): Promise<unknown> };
        }
      ).__TAURI_INTERNALS__;
      const got = (await internals.invoke("get_skin", { id: null })) as {
        value: { shells?: Shell[] };
      };
      const shell = (got.value.shells ?? []).find((x) => x.window === kind && !x.popup);
      const found = new Set<string>();
      const walk = (ns: Node[]): void => {
        for (const n of ns) {
          for (const t of n.triggers ?? [])
            if (t.run.kind === "launchPopup" && t.run.arg?.popup) found.add(t.run.arg.popup);
          walk(n.children ?? []);
        }
      };
      walk(shell?.root ?? []);
      return [...found];
    })) as string[];
    for (const name of names)
      if (!opened.has(`${w.label}:${name}`)) out.push(`${w.label}:${name} was never opened`);
  }
  return out;
}
