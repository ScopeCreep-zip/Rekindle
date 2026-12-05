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

export function fitChatArea(slot: HTMLElement): () => void {
  const tree = slot.closest(".skin-tree");
  if (!tree) return () => {};

  const fit = (): void => {
    const controls = Array.from(
      tree.querySelectorAll('[data-skin-role="button"][role="button"]')
    ).filter(
      (button) => !slot.contains(button) && !button.contains(slot) && !button.closest("[hidden]")
    );
    const insets = chatAreaInsets(
      slot.getBoundingClientRect(),
      controls.map((button) => button.getBoundingClientRect())
    );
    slot.style.setProperty("--chat-area-insets", insets.map((px) => `${px}px`).join(" "));
  };

  const resized = new ResizeObserver(fit);
  resized.observe(slot);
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
