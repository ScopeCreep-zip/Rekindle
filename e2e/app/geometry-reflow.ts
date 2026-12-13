/**
 * The reflowed frame's flex contract (ADR 0024), run in the page like the
 * other geometry checks. Split from geometry-page.ts by topic.
 */
import type { FlexContract } from "./geometry-page.ts";

/**
 * A reflowed window's flex contract (ADR 0024), or null when it lays no
 * reflowed frame: `.skin-reflow` lies `inset: 0` in the root, out of the
 * root's flow, so the contract is the frame's own. It is a column filling
 * the root's padding box (the root keeps its 1 px edge), with one growing
 * child (`.skin-reflow-body`; the grips are fixed) whose foot ends at the
 * frame's content box. Measured on the root, the frame's absence from its
 * flow read as no foot at all (Linux skc46t: "footerAtBottom false, foot
 * null" on every reflowed window).
 */
export function reflowContract(el: Element): FlexContract | null {
  const frame = el.querySelector(".skin-reflow");
  if (!frame) return null;
  const s = getComputedStyle(frame);
  const r = frame.getBoundingClientRect();
  const flow = Array.from(frame.children).filter((c) => {
    const cs = getComputedStyle(c);
    return (
      cs.display !== "none" &&
      cs.position !== "absolute" &&
      cs.position !== "fixed" &&
      c.getBoundingClientRect().height > 0
    );
  });
  const last = flow[flow.length - 1];
  return {
    display: s.display,
    direction: s.flexDirection,
    fillsWindow: Math.abs(r.height - el.clientHeight) <= 1,
    growing: flow.filter((c) => Number(getComputedStyle(c).flexGrow) > 0).length,
    footerAtBottom: last
      ? Math.abs(
          last.getBoundingClientRect().bottom -
            (r.bottom - parseFloat(s.borderBottomWidth) - parseFloat(s.paddingBottom))
        ) <= 1
      : false,
  };
}
