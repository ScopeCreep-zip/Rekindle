/** A Host-placed node's words (`NodeLabel`, plan SK2-N4d). */
export interface NodeLabel {
  /** The words to draw: "Communities" for N4. */
  text: string;
  /** [x, y, width, height] in px of the node's own box: the copied art's baked-in word on a
   *  tab, a renamed menu title's usable box (the node less its drawn frame, plan SK5); the
   *  label covers it and lays its text in it. Absent when the art carries no word. */
  cover?: [number, number, number, number];
  /** A built-in glyph drawn instead of text (an icon tab, plan SK3), centred in `cover`
   *  (the source icon's box); `text` is then its accessible name and tooltip. */
  glyph?: NodeGlyph;
  /** The source tab's word style (plan SK15), measured from its art: the words drawn at
   *  `sizePx`/`weight`/`color`, laid in `textBox` (not filled; `cover` hides the copied word).
   *  Absent: the shell's label style. */
  style?: LabelStyle;
  /** A label's cover and ink colours in each state its node draws, measured by the
   *  Host from the copied art's state frames (item 12c). */
  faces?: GlyphFaces;
  /** [x, width] in px of the node's box the words are laid in, clear of an icon the copied
   *  art draws at its start (BL22: StealthX's rail bullet). Absent: the whole box. */
  wordsSpan?: [number, number];
}

/** `GlyphFaces`: a Host label's cover and glyph or word colours per state (item 12c). */
export interface GlyphFaces {
  normal: GlyphFace;
  hover: GlyphFace;
  down: GlyphFace;
  disabled: GlyphFace;
  /** While the node's view is the shown one (T11: its Selected art, else its Down art). */
  selected: GlyphFace;
}

/** `GlyphFace`: one state's cover ground (one `#RRGGBB` per cover row, top to bottom) and
 *  the glyph's ink and shade, each a pixel of that state's art. */
interface GlyphFace {
  ground: string[];
  ink: string;
  shade: string;
}

/** `LabelStyle`: a source tab's word style (plan SK15). */
interface LabelStyle {
  sizePx: number;
  weight: number;
  /** `#RRGGBB`. */
  color: string;
  /** How the words sit in `textBox`, as the source word sits in its art. */
  align: "start" | "centre";
  /** [x, y, width, height] in px of the node's own box the words are laid in. */
  textBox: [number, number, number, number];
}

/** The built-in glyphs the shell draws (`NodeGlyph`). */
/** `communities`: the icon tab N4 places; `rekindle`: the app mark on a renamed, icon-sized
 *  menu title (plan SK5, XGlow's 24x22 file menu) and the brand mark over a pack's logo in a box
 *  at most 2:1; `rekindleWordmark`: the brand wordmark (flame and word) over a pack's logo or
 *  Xfire decor in a wider box, its cover the whole art box (design `br`). */
export type NodeGlyph =
  | "communities"
  | "rekindle"
  | "rekindleWordmark"
  | "rekindleMarkSmall"
  | "windowClose"
  | "windowMinimize"
  | "windowMaximize";
