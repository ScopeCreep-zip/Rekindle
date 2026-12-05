// The compact layout's faults (ADR 0024), run in the page: shared by
// reflow-fit and the native-Wayland switch checks, where a window kept
// its size and the skin lays reflowed.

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
  const body = root.querySelector(".skin-reflow-body");
  const overflow = [root, ...(body ? [body] : []), ...rows].filter(
    (element) => element.scrollWidth > element.clientWidth + 1
  );
  result.push(...overflow.map((element) => `Horizontal overflow in ${element.className}`));
  const icons = Array.from(root.querySelectorAll('[data-reflow-show="icon"][data-reflow-art]'));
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
  // A Text control shows its words, on one line: items wrap, words don't.
  const textFault = (el: Element): string | undefined => {
    const words = el.querySelector(".skin-reflow-label, .skin-node-label-text");
    if (!words || !(words.textContent ?? "").trim()) return `Empty text control ${id(el)}`;
    const range = document.createRange();
    range.selectNodeContents(words);
    const lines = new Set(Array.from(range.getClientRects()).map((r) => Math.round(r.top)));
    return lines.size > 1 ? `Wrapped words in ${id(el)}` : undefined;
  };
  for (const el of Array.from(root.querySelectorAll("[data-reflow-show=text]"))) {
    const fault = seen(el) ? textFault(el) : undefined;
    if (fault) result.push(fault);
  }
  for (const el of Array.from(root.querySelectorAll("[data-reflow-show=icon]"))) {
    if (!seen(el)) continue;
    // An Icon draws its art or the Host's glyph: never an empty box.
    const art = getComputedStyle(el).backgroundImage;
    if ((!art || art === "none") && !el.querySelector("svg")) result.push(`Empty icon ${id(el)}`);
  }

  const findSendFaults = (): string[] => {
    const sendFaults: string[] = [];
    const artSend = root.querySelector('[data-skin-role="slot:chatSend"][data-reflow-art]');
    const target = artSend?.querySelector(".message-input-send-btn");
    if (artSend && target && seen(artSend)) {
      const art = artSend.getBoundingClientRect();
      const press = target.getBoundingClientRect();
      if (
        [
          art.left - press.left,
          art.right - press.right,
          art.top - press.top,
          art.bottom - press.bottom,
        ].some((delta) => Math.abs(delta) > 0.5)
      ) {
        sendFaults.push("Send target does not fill its artwork");
      }
    }

    const send = root.querySelector(".message-input-send-label");
    if (!send || !seen(send)) return sendFaults;
    const text = document.createRange();
    text.selectNodeContents(send);
    if (text.getClientRects().length !== 1 || getComputedStyle(send).clipPath !== "none") {
      sendFaults.push("Send label is clipped or wraps");
    }
    return sendFaults;
  };
  /**
   * Text or a control laid over a kept frame row's art (ADR 0024): each tile
   * the Host keeps in a stack carries it (`--reflow-stack`, `reflow_frame`),
   * and the flow lays its title row and tabs within the head stack, its
   * actions within the foot and the rest between (`ReflowLayout.tsx`), so an
   * item outside its own stack on such a tile is a fault (Linux #83: Total
   * Chaos's friends heading on its MenuBar crossbar, its actions over its
   * BottomBar). The title row draws over the top band, as authored.
   */
  const frameArtFaults = (): string[] => {
    const body = root.querySelector(".skin-reflow-body");
    if (!body) return [];
    const result: string[] = [];
    const tiles = Array.from(root.querySelectorAll(":scope > .skin-frame > i"))
      .map((tile, n) => ({
        n: n + 1,
        tile,
        stack: getComputedStyle(tile).getPropertyValue("--reflow-stack").trim(),
      }))
      .filter((t) => t.stack !== "" && seen(t.tile));
    const own = (el: Element): string =>
      el.closest(".skin-reflow-head") ? "head" : el.closest(".skin-reflow-foot") ? "foot" : "";
    const meets = (a: DOMRect, b: DOMRect): boolean =>
      a.left < b.right - 1 && b.left < a.right - 1 && a.top < b.bottom - 1 && b.top < a.bottom - 1;
    // What shows of a box: the body scrolls and clips inside the grip zone.
    const port = body.getBoundingClientRect();
    const left = port.left + body.clientLeft;
    const top = port.top + body.clientTop;
    const shown = (b: DOMRect): DOMRect => {
      const x = Math.max(b.left, left);
      const y = Math.max(b.top, top);
      const w = Math.min(b.right, left + body.clientWidth) - x;
      const h = Math.min(b.bottom, top + body.clientHeight) - y;
      return new DOMRect(x, y, Math.max(w, 0), Math.max(h, 0));
    };
    const words = (el: Element): Node[] =>
      Array.from(el.childNodes).filter(
        (c) => c.nodeType === Node.TEXT_NODE && (c.textContent ?? "").trim() !== ""
      );
    // A control's box; a text's own line boxes, not its block's row.
    const boxes = (el: Element): DOMRect[] => {
      if (el.matches("[data-skin-on]")) return [shown(el.getBoundingClientRect())];
      return words(el).flatMap((w) => {
        const range = document.createRange();
        range.selectNodeContents(w);
        return Array.from(range.getClientRects()).map(shown);
      });
    };
    const texts = Array.from(body.querySelectorAll("*")).filter(
      (el) => el.matches("[data-skin-on]") || words(el).length > 0
    );
    for (const el of texts.filter(seen)) {
      const stack = own(el);
      const over = tiles.find(
        (t) =>
          t.stack !== stack &&
          boxes(el).some(
            (b) => b.width > 0 && b.height > 0 && meets(b, t.tile.getBoundingClientRect())
          )
      );
      if (over) result.push(`Over frame art ${id(el)} on tile ${over.n}`);
    }
    return result;
  };
  result.push(...findSendFaults());
  result.push(...frameArtFaults());
  return result;
}

/**
 * Where the compact layout's pieces lie wrong, run in the page: a cover
 * that does not fill the node it presses, a mount over a drawn control.
 */
function placeFaults(): string[] {
  const root = document.querySelector<HTMLElement>(".skin-reflow");
  if (!root) return [];
  const result: string[] = [];
  const seen = (el: Element): boolean => el.checkVisibility({ checkVisibilityCSS: true });
  const id = (el: Element): string => (el as HTMLElement).dataset.skinNode ?? el.className;
  // A cover presses over the drawn node it lies in (the Rekindle mark, a
  // menu title), filling it exactly.
  const fillsNode = (el: Element): boolean => {
    const mark = el.parentElement?.closest("[data-reflow-show=icon], [data-reflow-show=text]");
    if (!mark) return false;
    const c = el.getBoundingClientRect();
    const m = mark.getBoundingClientRect();
    return [c.left - m.left, c.top - m.top, c.right - m.right, c.bottom - m.bottom].every(
      (d) => Math.abs(d) <= 1
    );
  };
  for (const el of Array.from(root.querySelectorAll("[data-reflow-show=cover]"))) {
    if (seen(el) && !fillsNode(el))
      result.push(`Cover ${id(el)} does not fill the node it presses`);
  }

  // A mount (the shell's name field, a view) never lies over a drawn
  // control outside its own subtree (Linux skc41: Classic's name over the
  // wordmark).
  const drawn = Array.from(
    root.querySelectorAll("[data-reflow-show=icon], [data-reflow-show=text]")
  );
  const meets = (a: DOMRect, b: DOMRect): boolean =>
    a.left < b.right - 1 && b.left < a.right - 1 && a.top < b.bottom - 1 && b.top < a.bottom - 1;
  // What of a node shows: the body scrolls and clips inside the grip zone.
  const port = root.querySelector(".skin-reflow-body") ?? root;
  const r = port.getBoundingClientRect();
  const left = r.left + port.clientLeft;
  const top = r.top + port.clientTop;
  // Nothing for a node wholly outside the body's visible box (Linux dp46:
  // the skin's ChatButtonCall scrolled below it, under ResizeBottom).
  const shown = (d: Element): DOMRect | undefined => {
    const b = d.getBoundingClientRect();
    const x = Math.max(b.left, left);
    const y = Math.max(b.top, top);
    const w = Math.min(b.right, left + port.clientWidth) - x;
    const h = Math.min(b.bottom, top + port.clientHeight) - y;
    return w > 0 && h > 0 ? new DOMRect(x, y, w, h) : undefined;
  };
  const under = (a: DOMRect, d: Element): boolean => {
    const b = shown(d);
    return b !== undefined && meets(a, b);
  };
  const lies = (m: Element): Element | undefined =>
    drawn.find(
      (d) => seen(d) && !m.contains(d) && !d.contains(m) && under(m.getBoundingClientRect(), d)
    );
  // A resize grip lies in the frame's border zone, over no control and no
  // drawn node: a transparent grip still takes the press (Linux skc43).
  const pressable = Array.from(
    root.querySelectorAll(
      "[role=button], [role=menuitem], [role=tab], a, button, input, textarea, select, [data-skin-action]"
    )
  );
  for (const g of Array.from(root.querySelectorAll(".skin-reflow-grip"))) {
    const over = [...drawn, ...pressable].find(
      (d) => seen(d) && !g.contains(d) && under(g.getBoundingClientRect(), d)
    );
    if (over) result.push(`Grip ${(g as HTMLElement).dataset.reflowEdge} lies over ${id(over)}`);
  }
  // Measured against what shows, as the grips are: a control's part
  // clipped by the body is under nothing a user can press.
  for (const m of Array.from(root.querySelectorAll("[data-reflow-show=mount]"))) {
    const over = seen(m) && !m.matches("[data-skin-role=drag]") ? lies(m) : undefined;
    if (over) result.push(`Mount ${id(m)} lies over ${id(over)}`);
  }
  return result;
}

/**
 * What the compact layout fails to keep in view, run in the page: the
 * composer as the window opens, each view's width, a buddy list's tabs.
 */
function keepFaults(): string[] {
  const root = document.querySelector<HTMLElement>(".skin-reflow");
  if (!root) return [];
  const result: string[] = [];
  const seen = (el: Element): boolean => el.checkVisibility({ checkVisibilityCSS: true });
  const id = (el: Element): string => (el as HTMLElement).dataset.skinNode ?? el.className;
  const port = root.querySelector(".skin-reflow-body") ?? root;
  const top = port.getBoundingClientRect().top + port.clientTop;
  const tabs = Array.from(root.querySelectorAll('[data-skin-role^="tab:"]')).filter(seen);
  // A composer is in view as the window opens (Linux dp47: Classic's
  // group chat drew Send 17 px below the body's visible bottom).
  if (port.scrollTop === 0) {
    const bottom = top + port.clientHeight;
    for (const c of Array.from(
      root.querySelectorAll('[data-skin-role="slot:chatEdit"], [data-skin-role="slot:chatSend"]')
    ).filter(seen)) {
      const end = c.getBoundingClientRect().bottom;
      if (end > bottom + 1)
        result.push(`Composer ${id(c)} ends ${Math.round(end - bottom)} px below the window`);
    }
  }
  // No shown node lays with no box at all: a pack's control drawn 0 x 0 is
  // a hidden button (Linux dp46: InfoViewButton). A node empty in one axis
  // only (an empty typing notice, 190 x 0) keeps its place.
  for (const n of Array.from(root.querySelectorAll("[data-skin-node]")).filter(seen)) {
    const r = n.getBoundingClientRect();
    if (r.width === 0 && r.height === 0) result.push(`Node ${id(n)} lays 0 x 0`);
  }
  // A views container's shown view fills its width (Linux dp46: Classic's
  // BuddyView 161 px wide in its 346 px TabbedControl).
  for (const views of Array.from(root.querySelectorAll('[data-skin-role="views"]')).filter(seen)) {
    const s = getComputedStyle(views);
    const room = views.clientWidth - parseFloat(s.paddingLeft) - parseFloat(s.paddingRight);
    for (const v of Array.from(views.children).filter(
      (c) => c.matches("[data-skin-node]") && seen(c)
    )) {
      const w = v.getBoundingClientRect().width;
      if (w < room - 2)
        result.push(`View ${id(v)} fills ${Math.round(w)} of ${Math.round(room)} px`);
    }
  }
  // The tabs row is as tall as its tallest tab: the row scrolls across, so
  // in the body's column it could shrink under its tabs and the view below
  // lay over them (Linux #83 x11: Symbiosis's buddy list at its floor).
  for (const row of Array.from(root.querySelectorAll('[data-reflow-section="tabs"]')).filter(
    seen
  )) {
    const tall = Math.max(
      0,
      ...Array.from(row.children)
        .filter(seen)
        .map((c) => c.getBoundingClientRect().height)
    );
    if (row.clientHeight + 0.5 < tall)
      result.push(
        `Tabs row ${Math.round(row.clientHeight)} px is shorter than its ${Math.round(tall)} px tabs`
      );
  }
  // A tab stands in the tabs row wherever the pack nests it (Linux skc46t:
  // Onyx's, laid along its MenuBar, wrapped through the title row).
  for (const t of tabs.filter((t) => t.closest('[data-reflow-section="title"]')))
    result.push(`Tab ${id(t)} stands in the title row`);
  // A compact buddy list that draws tabs draws the Friends and Communities
  // tabs (Linux skc45: three packs showed only Communities). A list that
  // switches its views by one knob, or from a rail in its popup, draws no
  // `tab:` roles here and is not asked.
  if (root.closest('[data-skin-frame="main"]') && tabs.length > 0) {
    for (const view of ["friends", "communities"]) {
      if (!tabs.some((t) => t.matches(`[data-skin-role="tab:${view}"]`)))
        result.push(`No ${view} tab shown beside ${tabs.map(id).join(", ")}`);
    }
  }
  return result;
}

/**
 * What the compact layout draws wrong, run in the page: a focus ring the
 * body's edge would cut, and a slot's shell control painted with pack
 * art re-sliced to its words.
 */
function drawFaults(): string[] {
  const root = document.querySelector<HTMLElement>(".skin-reflow");
  const port = root?.querySelector<HTMLElement>(".skin-reflow-body");
  if (!root || !port) return [];
  const result: string[] = [];
  const seen = (el: Element): boolean => el.checkVisibility({ checkVisibilityCSS: true });
  const id = (el: Element): string => (el as HTMLElement).dataset.skinNode ?? el.className;
  // A focus ring (its outline width plus offset; 4 px, 00-focus.css, where
  // a programmatic focus draws none) stays inside the body's padding box,
  // which clips (Linux dp48: Alloy's attach button 3 px from its left
  // edge). Measured with the control focused, as skins-a11y measures it: a
  // message's action bar lies collapsed past its row's end until focus
  // opens it inside the row (Linux skc46t: read at rest, every chat's
  // message-action-btn was flagged while skins-a11y found no ring cut).
  const p = port.getBoundingClientRect();
  const inner = {
    left: p.left + port.clientLeft,
    right: p.left + port.clientLeft + port.clientWidth,
  };
  const focusable = 'button, input, textarea, select, a[href], [tabindex]:not([tabindex="-1"])';
  // A control an ancestor clips to nothing draws no ring to cut: a message's
  // hover actions (.message-actions, 0 px wide and overflow hidden, Linux
  // dom48b: the Reply button at x 380-404 drew nothing past the body).
  const clippedAway = (c: Element): boolean => {
    for (let a = c.parentElement; a && a !== port; a = a.parentElement) {
      const s = getComputedStyle(a);
      const r = a.getBoundingClientRect();
      const clips = s.overflowX !== "visible" || s.overflowY !== "visible";
      if (clips && (r.width === 0 || r.height === 0)) return true;
    }
    return false;
  };
  // The nearest ancestor inside the body that scrolls across.
  const across = (c: Element): HTMLElement | undefined => {
    for (let a = c.parentElement; a && a !== port; a = a.parentElement) {
      const x = getComputedStyle(a).overflowX;
      if ((x === "auto" || x === "scroll") && a.scrollWidth > a.clientWidth + 1) return a;
    }
    return undefined;
  };
  const focusRect = (c: HTMLElement): { r: DOMRect; left: number; right: number } => {
    const row = across(c);
    const restLeft = row?.scrollLeft ?? 0;
    const restTop = port.scrollTop;
    // Reveal a tab as keyboard focus does, then measure against the
    // scrollport that clips it and restore the capture's scroll position.
    if (row) c.scrollIntoView({ block: "nearest", inline: "nearest" });
    const r = c.getBoundingClientRect();
    const rowBox = row?.getBoundingClientRect();
    const left = row && rowBox ? rowBox.left + row.clientLeft : inner.left;
    const right = row ? left + row.clientWidth : inner.right;
    if (row) {
      row.scrollLeft = restLeft;
      port.scrollTop = restTop;
    }
    return { r, left, right };
  };
  const was = document.activeElement as HTMLElement | null;
  // Focus selects nothing: an unselected tab keeps its panel.
  const keepTab = (event: Event): void => {
    if (
      event.target instanceof Element &&
      event.target.matches('[role="tab"][aria-selected="false"]')
    )
      event.stopPropagation();
  };
  root.addEventListener("focus", keepTab, true);
  root.addEventListener("focusin", keepTab, true);
  try {
    for (const c of Array.from(port.querySelectorAll<HTMLElement>(focusable)).filter(seen)) {
      if ((c as HTMLButtonElement).disabled) continue;
      c.focus({ preventScroll: true });
      if (document.activeElement !== c) continue;
      const s = getComputedStyle(c);
      const ring =
        s.outlineStyle === "none"
          ? 4
          : Math.max(0, parseFloat(s.outlineWidth) + (parseFloat(s.outlineOffset) || 0));
      const { r, left, right } = focusRect(c);
      if (r.width === 0 || clippedAway(c)) continue;
      if (r.left - ring < left - 0.5 || r.right + ring > right + 0.5)
        result.push(
          `Control ${id(c)} leaves its ${ring} px focus ring no room at the body's edge (x ${Math.round(r.left)}-${Math.round(r.right)}, scrollport ${Math.round(left)}-${Math.round(right)})`
        );
    }
  } finally {
    root.removeEventListener("focus", keepTab, true);
    root.removeEventListener("focusin", keepTab, true);
    (document.activeElement as HTMLElement | null)?.blur();
    was?.focus({ preventScroll: true });
  }
  // An app control lays as every reflowed control does: no pack bitmap
  // re-sliced under it and no backing behind its words, read from the
  // computed style (Linux dp48: Combat's Send; dom48b: the reflowed
  // Symbiosis community's "Re-enrol this device", "Call" and "Leave" drawn
  // twice by their "4 fill" border image and ::before backing).
  for (const b of Array.from(root.querySelectorAll("button")).filter(seen)) {
    if (b.closest("[data-reflow-art]")) continue;
    if (getComputedStyle(b).borderImageSource !== "none")
      result.push(`Control ${id(b)} paints a border image`);
    if (/rgb\(/.test(getComputedStyle(b, "::before").backgroundImage))
      result.push(`Control ${id(b)} paints a region backing behind its words`);
  }
  return result;
}

/**
 * The conversation mount (critique T3, T28, G06, G08, G09): in the chat
 * area's slot the header, the lobby and the transcript stand in that order,
 * none over the next; the transcript keeps two lines (4rem, skin-reflow.css)
 * and is its own scroller, its thumb beside its messages, never the body's
 * or the header's. Each fault names the measured boxes.
 */
function conversationFaults(): string[] {
  const root = document.querySelector<HTMLElement>(".skin-reflow");
  const slot = root?.querySelector<HTMLElement>('[data-skin-role="slot:chatArea"]');
  const transcript = slot?.querySelector<HTMLElement>(".chat-message-area");
  if (!slot || !transcript) return [];
  const result: string[] = [];
  const box = (el: Element): string => {
    const r = el.getBoundingClientRect();
    return `${el.className.split(" ")[0]} y ${Math.round(r.top)}-${Math.round(r.bottom)}`;
  };
  const order = [".group-chat-header, .chat-peer-status", ".game-lobby", ".chat-message-area"]
    .map((q) => slot.querySelector<HTMLElement>(q))
    .filter((el): el is HTMLElement => el?.checkVisibility({ checkVisibilityCSS: true }) ?? false);
  for (let i = 1; i < order.length; i++) {
    const above = order[i - 1].getBoundingClientRect();
    const below = order[i].getBoundingClientRect();
    if (below.top < above.bottom - 0.5)
      result.push(`Conversation ${box(order[i])} lies over ${box(order[i - 1])}`);
  }
  const line = Number.parseFloat(getComputedStyle(document.documentElement).fontSize) * 4;
  const t = transcript.getBoundingClientRect();
  if (t.height < line - 0.5)
    result.push(
      `Transcript ${Math.round(t.height)} px tall, under ${Math.round(line)} px (${box(transcript)})`
    );
  const scrolls = (el: Element): boolean =>
    el.scrollHeight > el.clientHeight + 1 && /(auto|scroll)/.test(getComputedStyle(el).overflowY);
  if (transcript.scrollHeight > transcript.clientHeight + 1 && !scrolls(transcript))
    result.push(
      `Transcript overflows ${transcript.scrollHeight - transcript.clientHeight} px without its own scroller`
    );
  for (const header of Array.from(slot.querySelectorAll(".group-chat-header, .chat-peer-status"))) {
    if (header.contains(transcript)) continue;
    if (scrolls(header) && header.scrollHeight - header.clientHeight > 1)
      result.push(`Header ${box(header)} scrolls vertically beside the transcript`);
  }
  return result;
}

/**
 * The reflowed panes and composer (critique CO12, T25): a member group's
 * header lies inside its member list and the list inside the body; an
 * enabled Send centres on its composer's row and draws in enabled ink, not
 * the disabled token. Each fault names the measured boxes.
 */
function paneFaults(): string[] {
  const root = document.querySelector<HTMLElement>(".skin-reflow");
  const body = root?.querySelector<HTMLElement>(".skin-reflow-body");
  if (!root || !body) return [];
  const result: string[] = [];
  const seen = (el: Element): boolean => el.checkVisibility({ checkVisibilityCSS: true });
  const span = (r: DOMRect): string =>
    `x ${Math.round(r.left)}-${Math.round(r.right)} y ${Math.round(r.top)}-${Math.round(r.bottom)}`;
  const inside = (a: DOMRect, b: DOMRect): boolean =>
    a.left >= b.left - 0.5 && a.right <= b.right + 0.5;
  const b = body.getBoundingClientRect();
  for (const list of Array.from(root.querySelectorAll<HTMLElement>(".member-list")).filter(seen)) {
    const l = list.getBoundingClientRect();
    if (!inside(l, b)) result.push(`Member list ${span(l)} crosses the body ${span(b)}`);
    for (const header of Array.from(list.querySelectorAll(".member-group-header")).filter(seen)) {
      const h = header.getBoundingClientRect();
      if (!inside(h, l)) result.push(`Member group header ${span(h)} crosses its list ${span(l)}`);
    }
  }
  const probe = document.createElement("span");
  probe.style.color = "var(--color-xfire-text-disabled)";
  root.append(probe);
  const disabledInk = getComputedStyle(probe).color;
  probe.remove();
  for (const send of Array.from(
    root.querySelectorAll<HTMLButtonElement>('[data-skin-role^="slot:"] .message-input-send-btn')
  ).filter(seen)) {
    if (send.disabled || send.getAttribute("aria-disabled") === "true") continue;
    const shell = send.closest(".message-input-wrapper")?.querySelector(".message-input-shell");
    const s = send.getBoundingClientRect();
    if (shell && seen(shell)) {
      const r = shell.getBoundingClientRect();
      const mid = (s.top + s.bottom) / 2;
      if (mid < r.top - 0.5 || mid > r.bottom + 0.5)
        result.push(`Send ${span(s)} off its composer row ${span(r)}`);
    }
    if (getComputedStyle(send).color === disabledInk)
      result.push(`Enabled Send ${span(s)} draws the disabled ink ${disabledInk}`);
  }
  return result;
}

/** Every compact-layout fault of the window `b` is in (`compactFaults`, `placeFaults`, `keepFaults`, `drawFaults`, `conversationFaults`, `paneFaults`). */
export async function compactFindings(b: WebdriverIO.Browser): Promise<string[]> {
  return [
    ...((await b.execute(compactFaults)) as string[]),
    ...((await b.execute(placeFaults)) as string[]),
    ...((await b.execute(keepFaults)) as string[]),
    ...((await b.execute(drawFaults)) as string[]),
    ...((await b.execute(conversationFaults)) as string[]),
    ...((await b.execute(paneFaults)) as string[]),
  ];
}
