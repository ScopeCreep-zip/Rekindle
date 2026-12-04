// Plan item 15c, the page side of the clickables walk: what a window offers
// to press, read from the DOM, and the state a press may change. Every
// function here runs in the page (`browser.execute`), so each is
// self-contained: no imports, no closures over module values.

/** One control a window offers, as the page reads it. */
export interface Clickable {
  /** Stable across re-renders: the skin node's id, the menu item's id, else role, name and rank. */
  key: string;
  kind: "skinNode" | "button" | "tab" | "link" | "menuTitle" | "row";
  /** Its accessible name (aria-label, else its words). */
  name: string;
  /** A skin node's served press (`data-skin-action`: `launchPopup`, `menu:file`). */
  action?: string;
  /** It opens a menu or a popup. */
  popup: boolean;
  /** Styled or marked destructive. */
  danger: boolean;
  /** The Host's refusal (aria-disabled, its description or tooltip). */
  refused?: string;
  /** False when a point-press at its centre lands on something else. */
  reachable: boolean;
  rect: [number, number, number, number];
}

/** One item of an open menu. */
interface MenuEntry {
  key: string;
  name: string;
  role: string;
  checked: string | null;
  /** A checked item draws its mark (a box with size, or a served image). */
  markDrawn: boolean;
  cascade: boolean;
  disabled: boolean;
  danger: boolean;
}

/** What one open menu shows, for the log and the fit checks. */
export interface MenuShape {
  entries: MenuEntry[];
  separators: number;
  rect: [number, number, number, number];
  viewport: [number, number];
  scrolls: boolean;
  label: string;
}

/** What a press may change, read before and after it. */
export interface PageState {
  menus: number;
  dialogs: string[];
  intent: boolean;
  toasts: string[];
  target: string;
  view: string;
  focus: string;
}

/** The marker the driver presses by: set on one element at a time. */
export const TARGET = "data-clk-target";

/**
 * Every control in the window, outside open menus and dialogs, in document
 * order. With `mark`, the control keyed `mark` also takes the press marker
 * (`TARGET`), so the driver presses what this walk keyed, re-read each time.
 */
export function readClickables(mark?: string): Clickable[] {
  const ROWS = ".buddy-item, .channel-item, .member-item, .community-item, .category-header";
  const SELECTOR = [
    ROWS,
    "button",
    "a[href]",
    '[role="button"]',
    '[role="tab"]',
    '[role="menuitem"]',
    "[aria-haspopup]",
    '[data-skin-on]:not([data-skin-on="input"])',
  ].join(",");
  const OWN = `button, a[href], [role='tab'], [role='menuitem'], ${ROWS}`;
  const nameOf = (el: Element): string =>
    (el.getAttribute("aria-label") ?? el.getAttribute("title") ?? el.textContent ?? "")
      .replace(/\s+/g, " ")
      .trim()
      .slice(0, 60);
  /** Shown, sized, in the viewport, outside menus, dialogs and other controls. */
  const usable = (el: HTMLElement): boolean => {
    if (el.closest('[role="menu"], .intent-dialog, [data-popper-positioner]')) return false;
    if (el.closest("[hidden], [aria-hidden='true']") || el.matches("input, textarea, select"))
      return false;
    // A skin node inside a control that already counts is a layer of it.
    if (el.parentElement?.closest(SELECTOR) && !el.matches(OWN)) return false;
    const r = el.getBoundingClientRect();
    if (r.width < 2 || r.height < 2) return false;
    if (r.right <= 0 || r.bottom <= 0 || r.left >= innerWidth || r.top >= innerHeight) return false;
    const cs = getComputedStyle(el);
    return !(cs.visibility === "hidden" || cs.display === "none" || cs.pointerEvents === "none");
  };
  const reachableAt = (el: HTMLElement, r: DOMRect): boolean => {
    const cx = Math.min(innerWidth - 1, Math.max(0, r.left + r.width / 2));
    const cy = Math.min(innerHeight - 1, Math.max(0, r.top + r.height / 2));
    const hit = document.elementFromPoint(cx, cy);
    return hit !== null && (el === hit || el.contains(hit) || hit.contains(el));
  };
  const kindOf = (el: HTMLElement, role: string, node: string | null): Clickable["kind"] => {
    if (node) return "skinNode";
    if (role === "tab") return "tab";
    if (role === "a") return "link";
    if (role === "menuitem" || el.hasAttribute("aria-haspopup")) return "menuTitle";
    return el.matches(ROWS) ? "row" : "button";
  };
  const refusalOf = (el: HTMLElement): string | undefined =>
    el.getAttribute("aria-disabled") === "true" ||
    (el as HTMLButtonElement).disabled === true ||
    el.hasAttribute("data-disabled")
      ? (el.getAttribute("aria-description") ?? el.getAttribute("title") ?? "disabled")
      : undefined;
  for (const el of Array.from(document.querySelectorAll(`[${"data-clk-target"}]`)))
    el.removeAttribute("data-clk-target");
  const ranks = new Map<string, number>();
  const out: Clickable[] = [];
  for (const el of Array.from(document.querySelectorAll<HTMLElement>(SELECTOR))) {
    if (!usable(el)) continue;
    const r = el.getBoundingClientRect();
    const role = el.getAttribute("role") ?? el.tagName.toLowerCase();
    const node = el.getAttribute("data-skin-node");
    const name = nameOf(el);
    const base = node ? `node:${node}` : `${role}:${name}`;
    const rank = ranks.get(base) ?? 0;
    ranks.set(base, rank + 1);
    const key = rank === 0 ? base : `${base}#${rank}`;
    if (key === mark) el.setAttribute("data-clk-target", "");
    const action = el.getAttribute("data-skin-action") ?? undefined;
    out.push({
      key,
      kind: kindOf(el, role, node),
      name,
      action,
      popup: el.hasAttribute("aria-haspopup") || (action ?? "").startsWith("launchPopup"),
      danger:
        /-danger\b/.test(el.className.toString()) || el.getAttribute("data-role") === "destructive",
      refused: refusalOf(el),
      reachable: reachableAt(el, r),
      rect: [r.left, r.top, r.width, r.height].map(Math.round) as Clickable["rect"],
    });
  }
  return out;
}

/** The newest open menu's items and shape; null when none is open. */
export function readMenu(): MenuShape | null {
  const menus = Array.from(document.querySelectorAll<HTMLElement>('[role="menu"]')).filter(
    (m) => m.getBoundingClientRect().width > 0 && !m.closest(".skin-tree, .skin-reflow")
  );
  const menu = menus[menus.length - 1];
  if (!menu) return null;
  const items = Array.from(
    menu.querySelectorAll<HTMLElement>(
      '[role="menuitem"], [role="menuitemcheckbox"], [role="menuitemradio"]'
    )
  ).filter((i) => i.closest('[role="menu"]') === menu);
  const r = menu.getBoundingClientRect();
  return {
    entries: items.map((i, n) => {
      const name = (i.querySelector(".menu-row-label")?.textContent ?? i.textContent ?? "")
        .replace(/\s+/g, " ")
        .trim();
      const mark = i.querySelector<HTMLElement>(".menu-mark");
      const mr = mark?.getBoundingClientRect();
      return {
        key: i.getAttribute("data-menu-id") ?? `${name}#${n}`,
        name,
        role: i.getAttribute("role") ?? "",
        checked: i.getAttribute("aria-checked"),
        markDrawn: !!mr && mr.width > 0 && mr.height > 0,
        cascade: i.getAttribute("aria-haspopup") === "true" || i.hasAttribute("aria-haspopup"),
        disabled: i.hasAttribute("data-disabled") || i.getAttribute("aria-disabled") === "true",
        danger: /-danger\b/.test(i.className),
      };
    }),
    separators: menu.querySelectorAll('[role="separator"]').length,
    rect: [r.left, r.top, r.width, r.height].map(Math.round) as MenuShape["rect"],
    viewport: [innerWidth, innerHeight],
    scrolls: menu.scrollHeight > menu.clientHeight + 1,
    label: menu.getAttribute("aria-label") ?? menu.getAttribute("aria-labelledby") ?? "",
  };
}

/** Mark the newest menu's item `key` (its `data-menu-id`, else `name#index`); false when gone. */
export function markMenuItem(key: string): boolean {
  for (const el of Array.from(document.querySelectorAll("[data-clk-target]")))
    el.removeAttribute("data-clk-target");
  const menus = Array.from(document.querySelectorAll<HTMLElement>('[role="menu"]')).filter(
    (m) => m.getBoundingClientRect().width > 0 && !m.closest(".skin-tree, .skin-reflow")
  );
  const menu = menus[menus.length - 1];
  if (!menu) return false;
  const items = Array.from(
    menu.querySelectorAll<HTMLElement>(
      '[role="menuitem"], [role="menuitemcheckbox"], [role="menuitemradio"]'
    )
  ).filter((i) => i.closest('[role="menu"]') === menu);
  const item = items.find((i, n) => {
    const name = (i.querySelector(".menu-row-label")?.textContent ?? i.textContent ?? "")
      .replace(/\s+/g, " ")
      .trim();
    return (i.getAttribute("data-menu-id") ?? `${name}#${n}`) === key;
  });
  if (!item) return false;
  item.setAttribute("data-clk-target", "");
  return true;
}

/** The state a press may change, around the marked target. */
export function readState(): PageState {
  const target = document.querySelector<HTMLElement>("[data-clk-target]");
  const shown = (el: Element): boolean => (el as HTMLElement).getBoundingClientRect().width > 0;
  const attrs = (el: Element | null, names: string[]): string =>
    el ? names.map((n) => `${n}=${el.getAttribute(n) ?? ""}`).join(" ") : "gone";
  const frame = document.querySelector(".app-frame");
  return {
    menus: Array.from(document.querySelectorAll('[role="menu"]')).filter(shown).length,
    dialogs: Array.from(document.querySelectorAll('[role="dialog"], [role="alertdialog"]'))
      .filter((d) => shown(d) && !d.closest(".intent-dialog"))
      .map((d) => (d.getAttribute("aria-label") ?? d.className.toString()).slice(0, 40)),
    intent: Array.from(document.querySelectorAll(".intent-dialog")).some(shown),
    toasts: Array.from(document.querySelectorAll(".toast-item")).map((t) =>
      (t.textContent ?? "").trim().slice(0, 80)
    ),
    target: attrs(target, [
      "aria-pressed",
      "aria-checked",
      "aria-expanded",
      "aria-selected",
      "data-state",
      "data-expanded",
      "class",
    ]),
    view: [
      attrs(frame, ["data-skin-layout", "data-skin-signal-on", "data-window"]),
      Array.from(document.querySelectorAll('[aria-selected="true"], [aria-current]'))
        .map((e) => e.getAttribute("data-skin-node") ?? e.textContent?.trim().slice(0, 20))
        .join("|"),
      // The shown views, as the tree names them (`data-skin-role="view:<key>"`).
      Array.from(document.querySelectorAll('[data-skin-role^="view:"]'))
        .filter(shown)
        .map((e) => e.getAttribute("data-skin-role"))
        .join("|"),
      location.pathname,
    ].join(" ; "),
    focus:
      document.activeElement?.getAttribute("data-skin-node") ??
      document.activeElement?.getAttribute("data-menu-id") ??
      document.activeElement?.tagName ??
      "",
  };
}

/** Whether focus is on the marked element (or inside it): focus came back to the opener. */
export function focusOnTarget(): boolean {
  const target = document.querySelector("[data-clk-target]");
  const active = document.activeElement;
  return !!target && !!active && (target === active || target.contains(active));
}

/** One shown toast's fit (Linux critique: toasts covered the buddy list's action bar). */
export interface ToastFit {
  text: string;
  rect: [number, number, number, number];
  /** The served body region holding it (`role` and box), null when none does. */
  body: { role: string; rect: [number, number, number, number] } | null;
  /** The clickables its box crosses, by name and box. */
  crosses: string[];
}

/**
 * Every shown toast's box, the skin body region that holds it and the
 * clickables it crosses. The body is the smallest served content region
 * containing the toast: a reflowed window's body (inside `.skin-reflow`), an
 * authored tree's shown `views`, `slot:chatArea` or `infoView` (inside the
 * frame), or a window no skin lays, its `.app-frame`. The clickables are
 * `readClickables`' own set, less the toasts themselves, the window's grips
 * (guarded, never pressed) and a node holding the body (a frame's or view's
 * own ground press).
 */
export function readToastFit(): ToastFit[] {
  const ROWS = ".buddy-item, .channel-item, .member-item, .community-item, .category-header";
  const SELECTOR = [
    ROWS,
    "button",
    "a[href]",
    '[role="button"]',
    '[role="tab"]',
    '[role="menuitem"]',
    "[aria-haspopup]",
    '[data-skin-on]:not([data-skin-on="input"])',
  ].join(",");
  const GRIPS =
    '[data-skin-role="drag"], [data-skin-action^="dragWindow"], [data-skin-action^="resize"]';
  const skinned = document.querySelector(".skin-tree, .skin-reflow") !== null;
  const BODIES = skinned
    ? [
        ".skin-reflow .skin-reflow-body",
        '.skin-tree [data-skin-role="views"]',
        '.skin-tree [data-skin-role="slot:chatArea"]',
        '.skin-tree [data-skin-role="infoView"]',
      ]
    : [".app-frame"];
  const rectOf = (r: DOMRect): [number, number, number, number] =>
    [r.left, r.top, r.width, r.height].map(Math.round) as [number, number, number, number];
  const shown = (el: Element): boolean => {
    if (el.closest("[hidden], [aria-hidden='true']")) return false;
    const r = el.getBoundingClientRect();
    const cs = getComputedStyle(el);
    return r.width >= 2 && r.height >= 2 && cs.display !== "none" && cs.visibility !== "hidden";
  };
  const inside = (o: DOMRect, i: DOMRect): boolean =>
    i.left >= o.left - 0.5 &&
    i.top >= o.top - 0.5 &&
    i.right <= o.right + 0.5 &&
    i.bottom <= o.bottom + 0.5;
  const cross = (a: DOMRect, b: DOMRect): boolean =>
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
  const bodies = BODIES.flatMap((sel) => Array.from(document.querySelectorAll(sel))).filter(shown);
  const controls = Array.from(document.querySelectorAll<HTMLElement>(SELECTOR)).filter(
    (el) =>
      shown(el) &&
      !el.closest('.toast-container, [role="menu"], .intent-dialog, [data-popper-positioner]') &&
      !el.matches(GRIPS) &&
      getComputedStyle(el).pointerEvents !== "none"
  );
  return Array.from(document.querySelectorAll<HTMLElement>(".toast-item"))
    .filter(shown)
    .map((t) => {
      const r = t.getBoundingClientRect();
      const holders = bodies
        .filter((b) => inside(b.getBoundingClientRect(), r))
        .sort(
          (a, b) =>
            a.getBoundingClientRect().width * a.getBoundingClientRect().height -
            b.getBoundingClientRect().width * b.getBoundingClientRect().height
        );
      const body = holders[0];
      return {
        text: (t.textContent ?? "").trim().slice(0, 80),
        rect: rectOf(r),
        body: body
          ? {
              role:
                body.getAttribute("data-skin-role") ??
                (body.classList.contains("skin-reflow-body") ? "reflow-body" : "app-frame"),
              rect: rectOf(body.getBoundingClientRect()),
            }
          : null,
        crosses: controls
          .filter((c) => !(body && c.contains(body)) && cross(r, c.getBoundingClientRect()))
          .map(
            (c) =>
              `"${(c.getAttribute("aria-label") ?? c.textContent ?? "").replace(/\s+/g, " ").trim().slice(0, 40)}"` +
              ` (${c.getAttribute("data-skin-node") ?? c.tagName.toLowerCase()}) ${rectOf(c.getBoundingClientRect()).join(",")}`
          ),
      };
    });
}
