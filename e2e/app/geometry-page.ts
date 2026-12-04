// Plan E7.14 S4 (moved from E7.12's e2e/fixtures/layout.ts): the box,
// overflow, flex, focus and spacing checks, as page-side functions (the
// text, row and target checks are in geometry-page-text.ts). Each runs
// inside the window under test with its root element and one argument, and
// returns what it found wrong (an empty list or the expected object when
// nothing is). They cross into the page as source text (geometry.ts), so
// every function here is self-contained: no closures, no imports, only the
// `window.__geo` helpers `geometryLib` installs.

/** Overlays that are meant to sit on top of other content. */
export const OVERLAYS = [
  ".skip-link",
  "[role=dialog]",
  "[role=alertdialog]",
  "[role=tooltip]",
  "[role=menu]",
  "[role=listbox]",
  // Toasts and screen-reader announcers. A `role=log` (the message lists,
  // `LiveRegion`) is live too, but it is content and is checked.
  "[aria-live]:not([role=log])",
  ".sr-only",
];

interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface Clash {
  a: string;
  b: string;
  boxA: Box;
  boxB: Box;
}

/**
 * The page-side helpers, installed once per page as `window.__geo`. A
 * function's source crosses the boundary; closures do not.
 */
export function geometryLib(): void {
  const w = window as any;
  if (w.__geo) return;
  const describe = (el: Element): string => {
    const cls = typeof el.className === "string" && el.className.trim()
      ? "." + el.className.trim().split(/\s+/).slice(0, 3).join(".")
      : "";
    const text = (el.textContent ?? "").trim().slice(0, 24);
    // A skin tree's node by its id too, so a finding names it (a class says
    // only "skin-tree-button").
    const node = el.getAttribute("data-skin-node");
    return `${el.tagName.toLowerCase()}${cls}${node ? `[${node}]` : ""}${text ? ` "${text}"` : ""}`;
  };
  const shown = (el: Element): boolean => {
    // Also false under a closed <details> or other content-visibility: hidden.
    if (!el.checkVisibility({ visibilityProperty: true, opacityProperty: true })) return false;
    const s = getComputedStyle(el);
    if (s.display === "none" || s.visibility !== "visible" || Number(s.opacity) === 0) return false;
    const r = el.getBoundingClientRect();
    return r.width > 0 && r.height > 0;
  };
  const clips = (s: CSSStyleDeclaration) =>
    s.overflowX !== "visible" || s.overflowY !== "visible";
  /** The part of `r` left after every clipping ancestor (and `self`) and the viewport. */
  const visibleRect = (el: Element, r: DOMRect | Box): Box | null => {
    let x0 = "x" in r ? r.x : 0, y0 = r.y, x1 = x0 + ("w" in r ? r.w : r.width), y1 = y0 + ("h" in r ? r.h : r.height);
    for (let a: Element | null = el; a; a = a.parentElement) {
      const s = getComputedStyle(a);
      if (s.position === "fixed" && a !== el) break;
      if (clips(s)) {
        const c = a.getBoundingClientRect();
        x0 = Math.max(x0, c.left); y0 = Math.max(y0, c.top);
        x1 = Math.min(x1, c.right); y1 = Math.min(y1, c.bottom);
      }
    }
    x0 = Math.max(x0, 0); y0 = Math.max(y0, 0);
    x1 = Math.min(x1, window.innerWidth); y1 = Math.min(y1, window.innerHeight);
    return x1 - x0 > 0.5 && y1 - y0 > 0.5 ? { x: x0, y: y0, w: x1 - x0, h: y1 - y0 } : null;
  };
  const INTERACTIVE = "button, a[href], input, select, textarea, [role=button], [role=tab], [role=checkbox], [role=switch], [tabindex]:not([tabindex='-1'])";
  /** The glyph box of an element's own text, or null when it has none. */
  const textBox = (el: Element): Box | null => {
    let box: Box | null = null;
    for (const n of Array.from(el.childNodes)) {
      if (n.nodeType !== Node.TEXT_NODE || !(n.textContent ?? "").trim()) continue;
      const range = document.createRange();
      range.selectNodeContents(n);
      for (const r of Array.from(range.getClientRects())) {
        if (r.width < 0.5 || r.height < 0.5) continue;
        box = box
          ? ((): Box => {
              const x = Math.min(box!.x, r.left), y = Math.min(box!.y, r.top);
              return { x, y, w: Math.max(box!.x + box!.w, r.right) - x, h: Math.max(box!.y + box!.h, r.bottom) - y };
            })()
          : { x: r.left, y: r.top, w: r.width, h: r.height };
      }
    }
    return box;
  };
  /**
   * Where a control takes its press: its own box, or, when the element takes
   * no pointer events and its `::before` does, that pseudo-element's box. A
   * served cut press area (plan SK12) and a grip's band (SK11) keep the node
   * at its art box with `pointer-events: none` and take the press on a
   * `::before` laid at the served area, so the art box is not the target.
   */
  const pressBox = (el: Element): DOMRect | Box => {
    const r = el.getBoundingClientRect();
    const s = getComputedStyle(el);
    if (s.pointerEvents !== "none") return r;
    const b = getComputedStyle(el, "::before");
    if (b.content === "none" || b.pointerEvents === "none" || b.position !== "absolute") return r;
    // An absolute pseudo-element is placed from its element's padding box.
    return {
      x: r.left + parseFloat(s.borderLeftWidth) + parseFloat(b.left),
      y: r.top + parseFloat(s.borderTopWidth) + parseFloat(b.top),
      w: parseFloat(b.width),
      h: parseFloat(b.height),
    };
  };
  /**
   * How far the text `el` shows runs past its padding box sideways: each text
   * node's glyphs, cut by every clipping box between it and `el` (a Host
   * label's text span clips and ellipsizes on its own). A child's art drawn
   * past `el` is no text (a pack tab's button art, outdented 4 px around its
   * text node: a 68 px Communities tab scrolled to 72, crit49).
   */
  const textSpill = (el: Element): number => {
    const r = el.getBoundingClientRect();
    const s = getComputedStyle(el);
    const left = r.left + parseFloat(s.borderLeftWidth);
    const right = r.right - parseFloat(s.borderRightWidth);
    let spill = 0;
    const walk = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
    for (let n = walk.nextNode(); n; n = walk.nextNode()) {
      if (!(n.textContent ?? "").trim()) continue;
      const range = document.createRange();
      range.selectNodeContents(n);
      for (const g of Array.from(range.getClientRects())) {
        let x0 = g.left, x1 = g.right;
        for (let a = n.parentElement; a && a !== el; a = a.parentElement) {
          if (!clips(getComputedStyle(a))) continue;
          const c = a.getBoundingClientRect();
          x0 = Math.max(x0, c.left); x1 = Math.min(x1, c.right);
        }
        if (x1 - x0 >= 0.5) spill = Math.max(spill, left - x0, x1 - right);
      }
    }
    return spill;
  };
  w.__geo = {
    describe,
    shown,
    visibleRect,
    pressBox,
    textSpill,
    /** Visible interactive and text elements under `root`, outside the overlays. */
    candidates(root: Element, skip: string[]): { el: Element; box: Box }[] {
      const out: { el: Element; box: Box }[] = [];
      const skipSel = skip.join(", ");
      for (const el of Array.from(root.querySelectorAll("*"))) {
        if (skipSel && el.closest(skipSel)) continue;
        if (!shown(el)) continue;
        const own = el.matches(INTERACTIVE) ? pressBox(el) : textBox(el);
        if (!own) continue;
        const box = visibleRect(el, own);
        if (box) out.push({ el, box });
      }
      return out;
    },
    INTERACTIVE,
  };
}

/**
 * Of the controls `sels` names inside a skin tree, those that meet WCAG
 * 2.5.8 at the box they take presses on (`pressBox`): at least 24×24, or a
 * 24 px circle centred on it meets no other control's press box and no
 * other undersized control's circle. Axe measures an element's own box, which
 * for a cut press area (plan SK12) is the art, not the target.
 */
export function targetsMet(rootEl: Element, sels: string[]): string[] {
  const g = (window as any).__geo;
  const R = 12;
  const controls: { el: Element; box: Box }[] = [];
  for (const el of Array.from(rootEl.querySelectorAll(g.INTERACTIVE)) as Element[]) {
    if (!g.shown(el)) continue;
    const box = g.visibleRect(el, g.pressBox(el)) as Box | null;
    if (box) controls.push({ el, box });
  }
  const small = (b: Box): boolean => b.w < 2 * R || b.h < 2 * R;
  const centre = (b: Box): [number, number] => [b.x + b.w / 2, b.y + b.h / 2];
  // Whether the circle at (cx, cy) reaches into box b (strictly: touching is no hit).
  const reaches = (cx: number, cy: number, b: Box): boolean => {
    const dx = Math.max(b.x - cx, 0, cx - (b.x + b.w));
    const dy = Math.max(b.y - cy, 0, cy - (b.y + b.h));
    return dx * dx + dy * dy < R * R;
  };
  return sels.filter((sel) => {
    const el = document.querySelector(sel);
    if (!el?.closest(".skin-tree")) return false;
    const me = controls.find((c) => c.el === el);
    if (!me) return false;
    if (!small(me.box)) return true;
    const [cx, cy] = centre(me.box);
    return controls.every((c) => {
      if (c.el === el || c.el.contains(el) || el.contains(c.el)) return true;
      if (reaches(cx, cy, c.box)) return false;
      if (!small(c.box)) return true;
      const [ox, oy] = centre(c.box);
      return (ox - cx) ** 2 + (oy - cy) ** 2 >= (2 * R) ** 2;
    });
  });
}

/**
 * No two visible interactive or text elements under `root` intersect by
 * more than a pixel each way, unless one contains the other or one sits in
 * a declared overlay (`skip`: `OVERLAYS` plus a case's own).
 */
export function overlaps(rootEl: Element, skip: string[]): Clash[] {
  const g = (window as any).__geo;
  const items = g.candidates(rootEl, skip) as { el: Element; box: Box }[];
  const out: Clash[] = [];
  // Whether `label` is a Host label (`.skin-node-label`, or the reflowed
  // layout's `.skin-reflow-label`) of the skin node holding `other`: its own
  // control's words over that control's press plate (Linux skc46t: Combat's
  // InfoViewSwitchIn over its "Info view") (defined here: a check crosses
  // to the page as its source).
  const ownLabel = (label: Element, other: Element): boolean => {
    const owner = label
      .closest(".skin-node-label, .skin-reflow-label")
      ?.parentElement?.closest("[data-skin-node]");
    return !!owner && owner.contains(other);
  };
  // Whether `label` is a pack's decorative second ink of its control's
  // words: an aria-hidden Host label repeating the label of an ancestor
  // skin node that holds `other` (xSLIMFIRE's *MenuTextT, lighter blue and
  // cropped, over its *MenuText title; the title's press plate is `other`).
  const secondInk = (label: Element, other: Element): boolean => {
    const box = label.closest<HTMLElement>(".skin-node-label");
    if (!box || box.getAttribute("aria-hidden") !== "true") return false;
    const words = (label.textContent ?? "").trim();
    for (let p = box.parentElement?.parentElement?.closest("[data-skin-node]"); p; p = p.parentElement?.closest("[data-skin-node]")) {
      const own = p.querySelector(":scope > .skin-node-label .skin-node-label-text");
      if (own && (own.textContent ?? "").trim() === words) return p.contains(other);
    }
    return false;
  };
  for (let i = 0; i < items.length; i++) {
    for (let j = i + 1; j < items.length; j++) {
      const a = items[i], b = items[j];
      if (a.el.contains(b.el) || b.el.contains(a.el)) continue;
      // A Host label is its own control's words: it overlaps that control's
      // pressing part on purpose (a text-drawn pack's menu title carries
      // the label, its Part child the press), not a neighbour's.
      if (ownLabel(a.el, b.el) || ownLabel(b.el, a.el)) continue;
      if (secondInk(a.el, b.el) || secondInk(b.el, a.el)) continue;
      const overlapX = Math.min(a.box.x + a.box.w, b.box.x + b.box.w) - Math.max(a.box.x, b.box.x);
      const overlapY = Math.min(a.box.y + a.box.h, b.box.y + b.box.h) - Math.max(a.box.y, b.box.y);
      if (overlapX > 1 && overlapY > 1) out.push({ a: g.describe(a.el), b: g.describe(b.el), boxA: a.box, boxB: b.box });
    }
  }
  return out.slice(0, 12);
}

/** Neither the document nor `root` scrolls sideways (both 0 when fine). */
export function horizontalOverflow(rootEl: Element): { document: number; root: number } {
  const doc = document.scrollingElement!;
  return {
    document: doc.scrollWidth - doc.clientWidth,
    root: rootEl.scrollWidth - rootEl.clientWidth,
  };
}

/**
 * Every visible block-level text element fits its box or shows the declared
 * ellipsis. Form fields and declared scrollers (`overflow-x: auto|scroll`)
 * scroll by design.
 */
export function textOverflows(rootEl: Element, skip: string[]): { el: string; scrollWidth: number; clientWidth: number }[] {
  const g = (window as any).__geo;
  const out: { el: string; scrollWidth: number; clientWidth: number }[] = [];
  for (const { el } of g.candidates(rootEl, skip) as { el: HTMLElement }[]) {
    if (el.matches("input, textarea, select")) continue;
    // Text that does not fit needs text: a box holding none overflows only
    // by what the skin draws past it on purpose (a served ::before hit area
    // growing an 18 px button to 24 px, WCAG 2.5.8; a frame's ::after art).
    if ((el.textContent ?? "").trim() === "") continue;
    const s = getComputedStyle(el);
    if (s.display.startsWith("inline") && s.display !== "inline-block" && s.display !== "inline-flex") continue;
    if (s.overflowX === "auto" || s.overflowX === "scroll") continue;
    if (el.scrollWidth <= el.clientWidth + 1) continue;
    // What scrolls is a child's art, not words (textSpill).
    if (g.textSpill(el) <= 1) continue;
    if (s.textOverflow === "ellipsis" && s.overflowX !== "visible") continue;
    out.push({ el: g.describe(el), scrollWidth: el.scrollWidth, clientWidth: el.clientWidth });
  }
  return out.slice(0, 12);
}

export interface FlexContract {
  display: string;
  direction: string;
  fillsWindow: boolean;
  growing: number;
  footerAtBottom: boolean;
}

/** The contract every window root keeps (Preserve Flex Layout). */
export const FLEX_CONTRACT: FlexContract = {
  display: "flex",
  direction: "column",
  fillsWindow: true,
  growing: 1,
  footerAtBottom: true,
};

/**
 * The window root as a flex container: a full-height column with exactly
 * one growing child, its last in-flow child ending at the bottom of the
 * root's content box (`FLEX_CONTRACT` when kept).
 *
 * The content box, not the border box: every root is `.app-frame`, whose
 * border box is the skin's window frame (plan E7.7.7 `window.frame`,
 * `src/styles/generated/regions/window.css`: `border-width:
 * var(--skin-region-window-frame-border, 1px)`), as wide as the frame's
 * nine-slice edges (Symbiosis 13 px on every side) and
 * 1 px for the token look. The frame insets every child by that edge, the
 * footer included, so a footer held down ends `border-bottom-width` above
 * the root's outer bottom (measured 2026-11-20: 437 vs 450, 537 vs 550 on
 * Symbiosis's 13 px edge). A frame laid as padding instead (the chat
 * window's pack frame under the app titlebar, SK3/SK5: 0 border, 13 px
 * padding, r24 DM at 720x825) insets it the same way, so the foot is
 * measured against the content box: border and padding off. A footer that
 * stops short of the frame's inner edge (a margin, a wrapper that breaks
 * the flex chain) still fails.
 */
export function flexContract(el: Element): FlexContract {
  const s = getComputedStyle(el);
  const r = el.getBoundingClientRect();
  const flow = Array.from(el.children).filter((c) => {
    const cs = getComputedStyle(c);
    return cs.display !== "none" && cs.position !== "absolute" && cs.position !== "fixed" &&
      c.getBoundingClientRect().height > 0;
  });
  const last = flow[flow.length - 1];
  return {
    display: s.display,
    direction: s.flexDirection,
    fillsWindow: Math.abs(r.height - window.innerHeight) <= 1,
    growing: flow.filter((c) => Number(getComputedStyle(c).flexGrow) > 0).length,
    footerAtBottom: last
      ? Math.abs(last.getBoundingClientRect().bottom - (r.bottom - parseFloat(s.borderBottomWidth) - parseFloat(s.paddingBottom))) <= 1
      : false,
  };
}

/**
 * Where the window root's foot is, when the flex contract fails: its last
 * in-flow child and that child's bottom against the root's bottom, border
 * and padding, so the finding says by how much and against what.
 */
export function footerGap(el: Element): { last: string; lastBottom: number; rootBottom: number; borderBottom: number; paddingBottom: number } | null {
  const s = getComputedStyle(el);
  const flow = Array.from(el.children).filter((c) => {
    const cs = getComputedStyle(c);
    return cs.display !== "none" && cs.position !== "absolute" && cs.position !== "fixed" && c.getBoundingClientRect().height > 0;
  });
  const last = flow[flow.length - 1];
  if (!last) return null;
  return {
    last: `${last.tagName.toLowerCase()}.${(last.className || "").toString().split(" ").join(".")}`,
    lastBottom: Math.round(last.getBoundingClientRect().bottom * 10) / 10,
    rootBottom: Math.round(el.getBoundingClientRect().bottom * 10) / 10,
    borderBottom: parseFloat(s.borderBottomWidth),
    paddingBottom: parseFloat(s.paddingBottom),
  };
}

/** How a skin's tree sits in its window (plan SK4), at one size. */
export interface TreeFit {
  /** The tree's box lies inside the viewport. */
  inWindow: boolean;
  /** The tree's box and the viewport, px, so a finding says where it sticks out. */
  box: { left: number; top: number; right: number; bottom: number; viewport: [number, number] };
  /** The window's width and height beyond the tree's (the frame's outsets). */
  gapWidth: number;
  gapHeight: number;
  /** The window's height beyond the views node's (its content area). */
  viewsGapHeight: number | null;
}

/**
 * A tree-laid window's stand-in for the flex contract (plan SK4): the
 * pack places every node itself, so there is no flex chain to keep. What
 * the contract promised, content that fills the window and a foot held
 * down as it grows, holds when the tree lies inside the window and the
 * tree and its views node grow with it: the gaps stay the same at every
 * size (`checkWindow` compares them). Null when the window lays no tree.
 */
export function treeFit(root: Element): TreeFit | null {
  const tree = root.querySelector(".skin-tree");
  if (!tree) return null;
  const r = tree.getBoundingClientRect();
  const views = tree.querySelector('[data-skin-role="views"]');
  const v = views ? views.getBoundingClientRect() : null;
  return {
    inWindow: r.left >= -0.5 && r.top >= -0.5 && r.right <= window.innerWidth + 0.5 && r.bottom <= window.innerHeight + 0.5,
    box: {
      left: Math.round(r.left),
      top: Math.round(r.top),
      right: Math.round(r.right),
      bottom: Math.round(r.bottom),
      viewport: [window.innerWidth, window.innerHeight],
    },
    gapWidth: Math.round(window.innerWidth - r.width),
    gapHeight: Math.round(window.innerHeight - r.height),
    viewsGapHeight: v && v.height > 0 ? Math.round(window.innerHeight - v.height) : null,
  };
}

/**
 * Every focusable element under `root` takes focus, looks different in its
 * focused state (outline, shadow, border, background or text colour), and
 * a ring it draws (outline or box-shadow) is not cut by a clipping
 * ancestor.
 *
 * The focused state is forced, as Web Inspector's "force state" does:
 * WebKit matches `:focus`/`:focus-visible` only while the document has
 * system focus, and a test app's window is usually not frontmost on a
 * desktop in use (probe 2026-11-19: `document.hasFocus()` false,
 * `visibilityState` hidden, `activeElement` moved, `:focus` false), nor can
 * the suite take focus (macOS and Wayland refuse focus stealing), and the
 * driver's keys are untrusted events, so they set no keyboard modality.
 * Each rule that names `:focus-visible`, `:focus` or `:focus-within` gets a
 * clone right after it with the pseudo-class swapped for a data attribute,
 * so the cascade, specificity and order stay WebKit's own; the attribute is
 * set on the element (and on it and its ancestors for `:focus-within`)
 * while its computed style is read; the clones are removed at the end. A
 * rule for the unfocused state (`:not(:focus-visible)`) is swapped in place
 * instead, and put back at the end, since the forced element has no real
 * focus to turn the original off. The
 * app draws its own ring for every element (`*:focus-visible`,
 * src/styles/regions.toml), so no UA rule is needed.
 */
export function focusIndicators(rootEl: Element, skip: string[]): { el: string; why: string; to?: string }[] {
  const g = (window as any).__geo;
  const skipSel = skip.join(", ");
  const out: { el: string; why: string; to?: string }[] = [];
  const FOCUS = "data-geo-focus";
  const WITHIN = "data-geo-focus-within";
  const swap = (sel: string): string =>
    sel.replace(/:focus-visible\b/g, `[${FOCUS}]`).replace(/:focus-within\b/g, `[${WITHIN}]`).replace(/:focus(?![-\w])/g, `[${FOCUS}]`);
  type Owner = { cssRules: CSSRuleList; insertRule(rule: string, index: number): number; deleteRule(index: number): void };
  // A clone (`original` undefined) is deleted at the end; a swapped rule is
  // put back as `original`.
  const clones: { owner: Owner; rule: CSSRule; original?: string }[] = [];
  const isOwner = (r: unknown): r is Owner =>
    !!r && typeof (r as Owner).insertRule === "function" && (r as Owner).cssRules !== undefined;
  const clone = (owner: Owner): void => {
    for (let i = 0; i < owner.cssRules.length; i++) {
      const r = owner.cssRules[i];
      if (r instanceof CSSStyleRule && /:focus/.test(r.selectorText)) {
        const swapped = swap(r.selectorText) + r.cssText.slice(r.selectorText.length);
        if (/:not\([^)]*:focus/.test(r.selectorText)) {
          // A rule for the unfocused state (`:not(:focus-visible)`: the
          // visibly-disabled outline) is swapped in place: left as it is it
          // still matches the forced element, which has no real focus, where
          // WebKit's own focus would turn it off.
          const original = r.cssText;
          owner.insertRule(swapped, i + 1);
          owner.deleteRule(i);
          clones.push({ owner, rule: owner.cssRules[i], original });
          continue;
        }
        owner.insertRule(swapped, i + 1);
        clones.push({ owner, rule: owner.cssRules[i + 1] });
        i++;
        continue;
      }
      // @media, @supports, @layer, @container blocks and nested style rules.
      if (isOwner(r)) clone(r);
    }
  };
  for (const sheet of Array.from(document.styleSheets)) {
    let rules: CSSRuleList | null = null;
    try { rules = sheet.cssRules; } catch { rules = null; }
    if (rules) clone(sheet);
  }
  const look = (el: HTMLElement): string => {
    const s = getComputedStyle(el);
    return [s.outlineStyle, s.outlineWidth, s.outlineColor, s.boxShadow, s.backgroundColor,
      s.borderTopColor, s.borderRightColor, s.borderBottomColor, s.borderLeftColor, s.color].join("|");
  };
  const force = (el: HTMLElement, on: boolean): void => {
    el.toggleAttribute(FOCUS, on);
    for (let a: Element | null = el; a; a = a.parentElement) a.toggleAttribute(WITHIN, on);
  };
  // Measure an inactive tab's focus ring without activating the tab and
  // replacing the panel the spec is measuring.
  const keepTab = (event: Event): void => {
    if (event.target instanceof Element && event.target.matches('[role="tab"][aria-selected="false"]')) {
      event.stopPropagation();
    }
  };
  rootEl.addEventListener("focus", keepTab, true);
  rootEl.addEventListener("focusin", keepTab, true);
  try {
    const els = Array.from(rootEl.querySelectorAll(g.INTERACTIVE)) as HTMLElement[];
    for (const el of els) {
      if (skipSel && el.closest(skipSel)) continue;
      if (!g.shown(el) || (el as HTMLButtonElement).disabled) continue;
      el.scrollIntoView({ block: "nearest", inline: "nearest" });
      // Read before focusing, as E7.12's check did: a focus handler may
      // restyle the element itself (Kobalte highlights a menubar trigger on
      // focus), and that change is an indicator too.
      const before = look(el);
      el.focus();
      if (document.activeElement !== el) {
        // Where focus went instead, and any inert or aria-hidden ancestor (detail only: keys read el and why).
        const shut = el.closest("[inert], [aria-hidden='true']");
        const to = document.activeElement ? g.describe(document.activeElement) : "none";
        out.push({ el: g.describe(el), why: "not focusable", to: shut ? `${to}; under ${g.describe(shut)}` : to });
        continue;
      }
      force(el, true);
      const s = getComputedStyle(el);
      const after = look(el);
      const ow = s.outlineStyle === "none" ? 0 : parseFloat(s.outlineWidth) || 0;
      const shadow = s.boxShadow;
      const offset = parseFloat(s.outlineOffset) || 0;
      const r = el.getBoundingClientRect();
      force(el, false);
      if (after === before) { out.push({ el: g.describe(el), why: `no indicator${el.matches(":hover") ? " (hovered)" : ""}` }); continue; }
      if (ow === 0 && shadow === "none") continue;
      const grow = Math.max(0, ow + offset);
      const ring = { x: r.left - grow, y: r.top - grow, w: r.width + 2 * grow, h: r.height + 2 * grow };
      const seen = g.visibleRect(el.parentElement ?? el, ring);
      if (!seen || seen.w + 0.5 < ring.w || seen.h + 0.5 < ring.h) {
        out.push({ el: g.describe(el), why: `ring clipped to ${seen ? `${seen.w.toFixed(1)}x${seen.h.toFixed(1)}` : "nothing"} of ${ring.w.toFixed(1)}x${ring.h.toFixed(1)}` });
      }
    }
  } finally {
    rootEl.removeEventListener("focus", keepTab, true);
    rootEl.removeEventListener("focusin", keepTab, true);
    (document.activeElement as HTMLElement | null)?.blur();
    for (const { owner, rule, original } of clones.reverse()) {
      const i = Array.from(owner.cssRules).indexOf(rule);
      if (i < 0) continue;
      owner.deleteRule(i);
      if (original !== undefined) owner.insertRule(original, i);
    }
  }
  return out.slice(0, 12);
}

/**
 * The gaps the stylesheet declares on `containers` (computed `row-gap`,
 * `column-gap`, and each child's non-`auto` margins) sit on the spacing
 * grid: whole multiples of `--layout-grid` (`src/styles/global.css`). The
 * step is read from the page, never written here.
 */
export function spacingOffScale(rootEl: Element, containers: string[]): string[] {
  const raw = getComputedStyle(document.documentElement).getPropertyValue("--layout-grid").trim();
  if (!raw) return ["--layout-grid is not defined"];
  const probe = document.createElement("div");
  probe.style.position = "absolute";
  probe.style.width = raw;
  document.body.appendChild(probe);
  const step = probe.getBoundingClientRect().width;
  probe.remove();
  if (!(step > 0)) return [`--layout-grid is not a length ("${raw}")`];
  const onScale = (px: number) => Math.abs(px / step - Math.round(px / step)) < 0.01;
  const out: string[] = [];
  for (const sel of containers) {
    const found = Array.from(rootEl.querySelectorAll(sel));
    // A selector that matches nothing would pass vacuously.
    if (found.length === 0) out.push(`${sel} matches nothing`);
    for (const c of found) {
      const s = getComputedStyle(c);
      for (const [p, v] of [["row-gap", s.rowGap], ["column-gap", s.columnGap]]) {
        if (v !== "normal" && !onScale(parseFloat(v))) out.push(`${sel} ${p} ${v}`);
      }
      for (const child of Array.from(c.children)) {
        // A visually hidden announcer (`.sr-only`, 00-rules.css: 1 px,
        // clipped, its -1px margin part of the pattern) draws no spacing;
        // the other checks skip it too (OVERLAYS).
        if (child.matches(".sr-only")) continue;
        // The computed (not resolved) value keeps `auto`, which
        // distributes free space and is not a gap.
        const map = child.computedStyleMap();
        for (const p of ["margin-top", "margin-right", "margin-bottom", "margin-left"]) {
          const v = map.get(p);
          if (!(v instanceof CSSUnitValue)) continue;
          if (!onScale(v.to("px").value)) out.push(`${sel} > ${child.tagName.toLowerCase()}.${child.className} ${p} ${v}`);
        }
      }
    }
  }
  return out.slice(0, 12);
}
