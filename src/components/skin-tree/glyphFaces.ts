import type { JSX } from "solid-js";
import type { GlyphFaces } from "../../ipc/commands/dto_skin_tree";

const STATES = ["normal", "hover", "down", "disabled", "selected"] as const;

/** One state's ground rows as a hard-stopped vertical gradient: row `i` of `n` fills
 *  `i/n` to `(i+1)/n` of the cover, so a plate graded top to bottom stays graded. */
function rows(ground: readonly string[]): string {
  const n = ground.length;
  if (n === 0) return "none";
  const stops = ground.map((c, i) => `${c} ${(i * 100) / n}% ${((i + 1) * 100) / n}%`);
  return `linear-gradient(to bottom, ${stops.join(", ")})`;
}

/**
 * The custom properties of a glyph label's faces (item 12c, `glyph_face.rs`): each state's
 * cover ground and glyph or word ink and shade, which `skin-tree.css` switches with the
 * node's state (`:hover`, `:active`, `[data-state="disabled"]`, `[data-selected]`), as the
 * pack's own state art switches.
 */
export function faceVars(faces: GlyphFaces): JSX.CSSProperties {
  const out: JSX.CSSProperties = {};
  for (const s of STATES) {
    const f = faces[s];
    out[`--face-ground-${s}`] = rows(f.ground);
    out[`--face-ink-${s}`] = f.ink;
    out[`--face-shade-${s}`] = f.shade;
  }
  return out;
}
