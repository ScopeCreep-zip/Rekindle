// Plan E7.14 S4: the focus-indicator check, as a page-side function, split
// from geometry-page.ts by topic. The same rules hold: it runs inside the
// window under test with its root element and one argument, returns what it
// found wrong, and crosses into the page as source text (geometry.ts), so it
// is self-contained, using only the `window.__geo` helpers geometry-page.ts's
// `geometryLib` installs.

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
export function focusIndicators(
  rootEl: Element,
  skip: string[]
): { el: string; why: string; to?: string }[] {
  const g = (window as any).__geo;
  const skipSel = skip.join(", ");
  const out: { el: string; why: string; to?: string }[] = [];
  const FOCUS = "data-geo-focus";
  const WITHIN = "data-geo-focus-within";
  const swap = (sel: string): string =>
    sel
      .replace(/:focus-visible\b/g, `[${FOCUS}]`)
      .replace(/:focus-within\b/g, `[${WITHIN}]`)
      .replace(/:focus(?![-\w])/g, `[${FOCUS}]`);
  type Owner = {
    cssRules: CSSRuleList;
    insertRule(rule: string, index: number): number;
    deleteRule(index: number): void;
  };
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
    try {
      rules = sheet.cssRules;
    } catch {
      rules = null;
    }
    if (rules) clone(sheet);
  }
  const look = (el: HTMLElement): string => {
    const s = getComputedStyle(el);
    return [
      s.outlineStyle,
      s.outlineWidth,
      s.outlineColor,
      s.boxShadow,
      s.backgroundColor,
      s.borderTopColor,
      s.borderRightColor,
      s.borderBottomColor,
      s.borderLeftColor,
      s.color,
    ].join("|");
  };
  const force = (el: HTMLElement, on: boolean): void => {
    el.toggleAttribute(FOCUS, on);
    for (let a: Element | null = el; a; a = a.parentElement) a.toggleAttribute(WITHIN, on);
  };
  // Measure an inactive tab's focus ring without activating the tab and
  // replacing the panel the spec is measuring.
  const keepTab = (event: Event): void => {
    if (
      event.target instanceof Element &&
      event.target.matches('[role="tab"][aria-selected="false"]')
    ) {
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
        out.push({
          el: g.describe(el),
          why: "not focusable",
          to: shut ? `${to}; under ${g.describe(shut)}` : to,
        });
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
      if (after === before) {
        out.push({
          el: g.describe(el),
          why: `no indicator${el.matches(":hover") ? " (hovered)" : ""}`,
        });
        continue;
      }
      if (ow === 0 && shadow === "none") continue;
      const grow = Math.max(0, ow + offset);
      const ring = {
        x: r.left - grow,
        y: r.top - grow,
        w: r.width + 2 * grow,
        h: r.height + 2 * grow,
      };
      const seen = g.visibleRect(el.parentElement ?? el, ring);
      if (!seen || seen.w + 0.5 < ring.w || seen.h + 0.5 < ring.h) {
        out.push({
          el: g.describe(el),
          why: `ring clipped to ${seen ? `${seen.w.toFixed(1)}x${seen.h.toFixed(1)}` : "nothing"} of ${ring.w.toFixed(1)}x${ring.h.toFixed(1)}`,
        });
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
