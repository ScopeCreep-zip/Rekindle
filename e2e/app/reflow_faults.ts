// The compact layout's faults (ADR 0024), run in the page: shared by
// reflow-fit and the native-Wayland switch checks, where a window kept
// its size and the skin lays reflowed.

/**
 * What the compact layout (`.skin-reflow`) gets wrong, run in the page: its
 * frame edge, decorative nodes drawn, horizontal overflow, an icon over 48
 * px, a control under 24 x 24 (ADR 0024, WCAG 2.5.8), a Text control without
 * words or whose words wrap, an Icon that draws nothing, and a clipped Send.
 */
export function compactFaults(): string[] {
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

  const send = root.querySelector(".message-input-send-label");
  if (!send) return result;
  const text = document.createRange();
  text.selectNodeContents(send);
  if (text.getClientRects().length !== 1 || getComputedStyle(send).clipPath !== "none") {
    result.push("Send label is clipped or wraps");
  }
  return result;
}
