type Box = Pick<DOMRectReadOnly, "left" | "top" | "right" | "bottom">;

/** Keep a rectangular transcript clear of controls crossing an authored slot edge. */
export function chatAreaInsets(
  slot: Box,
  controls: readonly Box[]
): [number, number, number, number] {
  let { left, top, right, bottom } = slot;
  for (const control of controls) {
    if (
      control.left >= control.right ||
      control.top >= control.bottom ||
      control.left >= right ||
      control.right <= left ||
      control.top >= bottom ||
      control.bottom <= top
    )
      continue;

    const rightInset = right - control.left;
    const leftInset = control.right - left;
    const bottomInset = bottom - control.top;
    const topInset = control.bottom - top;
    const shortest = Math.min(rightInset, leftInset, bottomInset, topInset);
    if (shortest === rightInset) right = control.left;
    else if (shortest === leftInset) left = control.right;
    else if (shortest === bottomInset) bottom = control.top;
    else top = control.bottom;
  }
  return [top - slot.top, slot.right - right, slot.bottom - bottom, left - slot.left];
}

/** Leave a single line of title text between the window's caption buttons. */
export function chatTitleInsets(title: Box, controls: readonly Box[]): [number, number] {
  let left = 0;
  let right = 0;
  for (const control of controls) {
    if (
      control.left >= control.right ||
      control.top >= control.bottom ||
      control.left >= title.right ||
      control.right <= title.left ||
      control.top >= title.bottom ||
      control.bottom <= title.top
    )
      continue;
    const fromLeft = control.right - title.left;
    const fromRight = title.right - control.left;
    if (fromLeft < fromRight) left = Math.max(left, fromLeft);
    else right = Math.max(right, fromRight);
  }
  return [left, right];
}

function fitInsideTree(
  element: HTMLElement,
  selector: string,
  apply: (box: Box, controls: Box[]) => void
): () => void {
  const tree = element.closest(".skin-tree");
  if (!tree) return () => {};

  const fit = (): void => {
    const controls = Array.from(tree.querySelectorAll(selector)).filter(
      (button) =>
        !element.contains(button) && !button.contains(element) && !button.closest("[hidden]")
    );
    apply(
      element.getBoundingClientRect(),
      controls.map((button) => button.getBoundingClientRect())
    );
  };

  const resized = new ResizeObserver(fit);
  resized.observe(element);
  window.addEventListener("resize", fit);
  const changed = new MutationObserver((records) => {
    if (
      records.some(
        ({ target }) =>
          target === tree || (target instanceof Element && target.hasAttribute("data-skin-node"))
      )
    )
      fit();
  });
  changed.observe(tree, {
    subtree: true,
    childList: true,
    attributeFilter: ["hidden", "data-state"],
  });
  fit();
  return () => {
    resized.disconnect();
    changed.disconnect();
    window.removeEventListener("resize", fit);
  };
}

export function fitChatArea(slot: HTMLElement): () => void {
  return fitInsideTree(slot, '[data-skin-role="button"][role="button"]', (box, controls) => {
    const insets = chatAreaInsets(box, controls);
    slot.style.setProperty("--chat-area-insets", insets.map((px) => `${px}px`).join(" "));
  });
}

export function fitChatTitle(title: HTMLElement): () => void {
  const buttons =
    '[role="button"]:is([data-skin-action="close"], [data-skin-action="minimize"], [data-skin-action="maximize"])';
  return fitInsideTree(title, buttons, (box, controls) => {
    const [left, right] = chatTitleInsets(box, controls);
    title.style.setProperty("--chat-title-left", `${left}px`);
    title.style.setProperty("--chat-title-right", `${right}px`);
  });
}
