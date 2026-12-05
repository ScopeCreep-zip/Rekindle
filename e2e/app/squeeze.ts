// The size a spec squeezes a tree-laid window to, to see it reflowed (ADR
// 0024): the window's served floor, never a literal below its minimum
// (crit49 branding x11: "wanted {327x341}", 80 px under a 407 px minimum,
// below the 396 px floor the desktop holds the window to, so the viewport
// stayed at 396 and the spec failed).
import type { Size } from "./window_cases.ts";

/** The served floor, which the window can take and which lies below its minimum on some axis. */
export function squeezedSize(limits: { min: Size; floor: Size }): Size {
  const { min, floor } = limits;
  if (floor.width >= min.width && floor.height >= min.height) {
    throw new Error(
      `the window's floor ${floor.width}x${floor.height} is not below its minimum ${min.width}x${min.height}: it cannot be squeezed to reflow`
    );
  }
  return { width: floor.width, height: floor.height };
}
