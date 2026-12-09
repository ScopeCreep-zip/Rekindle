/** Read the rendered title in its own box. This function runs in the webview. */
export function titleInk(
  node: HTMLElement
): { kind: "text" | "mark" | "art"; words?: string } | null {
  const box = node.getBoundingClientRect();
  const visible = (el: Element): boolean =>
    el.checkVisibility({ opacityProperty: true, visibilityProperty: true });
  const inside = (el: Element, ink: DOMRect): boolean => {
    let left = Math.max(0, box.left, ink.left);
    let right = Math.min(innerWidth, box.right, ink.right);
    let top = Math.max(0, box.top, ink.top);
    let bottom = Math.min(innerHeight, box.bottom, ink.bottom);
    for (let a: Element | null = el; a; a = a.parentElement) {
      const style = getComputedStyle(a);
      const clip = a.getBoundingClientRect();
      if (style.overflowX !== "visible") {
        left = Math.max(left, clip.left);
        right = Math.min(right, clip.right);
      }
      if (style.overflowY !== "visible") {
        top = Math.max(top, clip.top);
        bottom = Math.min(bottom, clip.bottom);
      }
    }
    return right > left && bottom > top;
  };
  const hasColor = (color: string): boolean => color !== "none" && color !== "rgba(0, 0, 0, 0)";
  if (box.width < 4 || box.height < 4 || !visible(node)) return null;
  const text = node.querySelector<HTMLElement>(":scope > .skin-node-label .skin-node-label-text");
  const words = text?.textContent?.trim();
  if (text && words) {
    const style = getComputedStyle(text);
    const range = document.createRange();
    range.selectNodeContents(text);
    if (
      visible(text) &&
      parseFloat(style.fontSize) > 0 &&
      hasColor(style.webkitTextFillColor || style.color) &&
      Array.from(range.getClientRects()).some((ink) => inside(text, ink))
    ) {
      return { kind: "text", words };
    }
  }
  const mark = node.querySelector(":scope > .skin-node-glyph > .skin-node-glyph-brand");
  if (mark && visible(mark)) {
    for (const shape of mark.querySelectorAll("path")) {
      const style = getComputedStyle(shape);
      if (
        visible(shape) &&
        Number(style.fillOpacity) > 0 &&
        hasColor(style.fill) &&
        inside(shape, shape.getBoundingClientRect())
      ) {
        return { kind: "mark" };
      }
    }
  }
  const owner = node.dataset.skinTitleArt;
  if (owner) {
    const selector = `[data-skin-node="${CSS.escape(owner)}"]`;
    const art = node.closest(selector) ?? node.querySelector(selector);
    // The skin is already shown with its art decoded. Require the image
    // layer on the specific node the Host measured, including parent art.
    if (
      art &&
      visible(art) &&
      getComputedStyle(art).backgroundImage.includes("url(") &&
      inside(art, art.getBoundingClientRect())
    ) {
      return { kind: "art" };
    }
  }
  return null;
}
