import { type Component, createSignal, type JSX, onCleanup, Show } from "solid-js";
import { Dynamic } from "solid-js/web";
import type { NodeGlyph, NodeLabel, ReflowNode } from "../../ipc/commands/dto_skin_tree";
import { BrandGlyph } from "./BrandGlyphs";
import COMMUNITIES from "./communities-glyph.json";
import { faceVars } from "./glyphFaces";

/**
 * The words the Host serves on a node it placed (plan SK2-N4d): over the
 * node's art, centred in `cover` (filled with the skin's ground so the copied
 * art's own word is hidden) or in the whole box. Presses pass through to
 * the node; its accessible name stays the action's.
 */
/** The label's drawn size, and the smallest it is fitted down to. */
const LABEL_PX = 11;
const LABEL_FLOOR_PX = 8;

const NodeLabelView: Component<{ label: NodeLabel }> = (props) => {
  const box = (): JSX.CSSProperties | undefined => {
    const c = props.label.cover;
    return c
      ? {
          "--label-x": `${c[0]}px`,
          "--label-y": `${c[1]}px`,
          "--label-w": `${c[2]}px`,
          "--label-h": `${c[3]}px`,
        }
      : undefined;
  };
  // A word too wide for its box at 11 px (SK5: "Rekindle" in Symbiosis's and Alloy's 44-45 px
  // titles) is drawn a pixel smaller at a time, down to the packs' own smallest tab words (8 px,
  // xSLIMFIRE's); a box too narrow even then still ellipsizes. The skin font is not bundled, so
  // the fit is measured in the font the engine actually lays (Linux skc46t: "Communities" in the
  // fallback sans was 72 px in Onyx's, Simple X's and Space Cowboy's 68 px tabs at 10 px).
  const [fit, setFit] = createSignal<number | undefined>(undefined);
  const fitText = (el: HTMLSpanElement): void => {
    const measure = (): void => {
      const available = el.parentElement?.clientWidth;
      if (!el.isConnected || !available) return;
      const size = Number.parseFloat(getComputedStyle(el).fontSize);
      if (!(size > 0)) return;
      const cover = props.label.cover;
      const normal =
        props.label.style?.sizePx ?? Math.min(LABEL_PX, cover ? cover[3] - 2 : LABEL_PX);
      const range = el.ownerDocument.createRange();
      range.selectNodeContents(el);
      const width = range.getBoundingClientRect().width;
      const floor = props.label.style ? 1 : Math.min(LABEL_FLOOR_PX, normal);
      const fitted = Math.max(floor, Math.floor(((available + 0.5) * size) / width));
      setFit(fitted < normal ? fitted : undefined);
    };
    const ro = new ResizeObserver(measure);
    ro.observe(el.parentElement ?? el);
    onCleanup(() => ro.disconnect());
  };
  // The source tab's word style (plan SK15, `label_style.rs`): the Host fitted the words at
  // `sizePx` in `textBox`, a box wider than the cover that hides the copied word (xSLIMFIRE's
  // "Communities", 8 px bold in 53 px; laid in its 22 px cover it showed 3 letters, skc46t).
  const styled = (): JSX.CSSProperties | undefined => {
    const st = props.label.style;
    return st
      ? {
          "--label-x": `${st.textBox[0]}px`,
          "--label-y": `${st.textBox[1]}px`,
          "--label-w": `${st.textBox[2]}px`,
          "--label-h": `${st.textBox[3]}px`,
          "--label-size": `${st.sizePx}px`,
          "--label-weight": `${st.weight}`,
          "--label-color": st.color,
        }
      : undefined;
  };
  // The copied art's colours per state (item 12c, T12): on the cover, the glyph and the words.
  const faces = (): JSX.CSSProperties | undefined =>
    props.label.faces ? faceVars(props.label.faces) : undefined;
  const hasFaces = (): "" | undefined => (props.label.faces ? "" : undefined);
  // BL22: words beside an icon the copied art draws at its start.
  const span = (): JSX.CSSProperties | undefined => {
    const s = props.label.wordsSpan;
    return s ? { "--label-x": `${s[0]}px`, "--label-w": `${s[1]}px` } : undefined;
  };
  return (
    <Show
      when={props.label.glyph}
      fallback={
        <Show
          when={styled()}
          fallback={
            <span
              class="skin-node-label"
              data-cover={props.label.cover ? "" : undefined}
              data-faces={hasFaces()}
              data-span={props.label.wordsSpan ? "" : undefined}
              data-tight={fit() === undefined ? undefined : ""}
              style={{
                ...box(),
                ...span(),
                ...faces(),
                "--label-fit": fit() === undefined ? undefined : `${fit()}px`,
              }}
              aria-hidden="true"
            >
              <span class="skin-node-label-text" ref={fitText}>
                {props.label.text}
              </span>
            </span>
          }
        >
          {(words) => (
            <>
              <Show when={props.label.cover}>
                <span
                  class="skin-node-label"
                  data-cover=""
                  data-faces={hasFaces()}
                  style={{ ...box(), ...faces() }}
                  aria-hidden="true"
                />
              </Show>
              <span
                class="skin-node-label"
                data-styled=""
                data-align={props.label.style?.align}
                data-faces={hasFaces()}
                data-tight={fit() === undefined ? undefined : ""}
                style={{
                  ...words(),
                  ...faces(),
                  "--label-fit": fit() === undefined ? undefined : `${fit()}px`,
                }}
                aria-hidden="true"
              >
                <span class="skin-node-label-text" ref={fitText}>
                  {props.label.text}
                </span>
              </span>
            </>
          )}
        </Show>
      }
    >
      {(glyph) => (
        <span
          class="skin-node-label skin-node-glyph"
          data-cover={props.label.cover ? "" : undefined}
          data-faces={hasFaces()}
          style={{ ...box(), ...faces() }}
          title={props.label.text}
        >
          <NodeGlyphView glyph={glyph()} />
          <span class="sr-only">{props.label.text}</span>
        </span>
      )}
    </Show>
  );
};

/**
 * What a reflowed node with no label of its own draws (ADR 0024): a Text
 * node the Host's words, an Icon whose pack art is no compact icon the
 * Host's sign (a window control's close cross); its name is its button's.
 */
export const ServedLabel: Component<{ served: ReflowNode }> = (props) => (
  <>
    <Show when={props.served.show === "text" ? props.served.label : undefined}>
      {(text) => <span class="skin-reflow-label">{text()}</span>}
    </Show>
    <Show when={props.served.show === "icon" ? props.served.glyph : undefined}>
      {(glyph) => (
        <span class="skin-node-label skin-node-glyph" aria-hidden="true">
          <NodeGlyphView glyph={glyph()} />
        </span>
      )}
    </Show>
  </>
);

/** A window control's sign (`windowClose`, `windowMinimize`, `windowMaximize`), in the current colour. */
const WindowGlyph: Component<{ d: string }> = (props) => (
  <svg class="skin-node-glyph-svg" viewBox="0 0 24 24" aria-hidden="true">
    <path
      d={props.d}
      fill="none"
      stroke="currentColor"
      stroke-width="2.5"
      stroke-linecap="round"
      stroke-linejoin="round"
    />
  </svg>
);

/** A polygon's `points`, from the shared drawing's `[x, y]` pairs. */
const points = (poly: number[][]): string => poly.map((p) => p.join(",")).join(" ");

/**
 * The community mark (item 12c): a meeting hall, a wide hipped roof on two posts over its
 * door, a symbol no built-in strip draws and no figure (`glyph_distinct_tests.rs` holds
 * its silhouette and outline apart from every strip icon, `glyph_motif_tests.rs` keeps
 * people out of it), drawn from `communities-glyph.json`, the polygons the Host's tests
 * rasterise. Its view box is the drawing's own wide box, so it fills a wide cover. The
 * roof takes the copied icon's ink, the posts and door its shade
 * (`--face-ink`/`--face-shade`, measured per state by the Host).
 */
const CommunitiesGlyph: Component = () => (
  <svg class="skin-node-glyph-svg" viewBox={COMMUNITIES.viewBox.join(" ")} aria-hidden="true">
    {COMMUNITIES.ink.map((poly) => (
      <polygon class="rk-glyph-ink" points={points(poly)} />
    ))}
    {COMMUNITIES.shade.map((poly) => (
      <polygon class="rk-glyph-shade" points={points(poly)} />
    ))}
  </svg>
);

/**
 * Each built-in glyph's drawing (plan SK3, BR): the community hall in its
 * measured faces, the Rekindle marks in theirs, centred in the node's box
 * with their aspect kept. A `Record` over every `NodeGlyph`, so a variant the
 * Host adds without a drawing fails tsc rather than rendering nothing.
 */
const NODE_GLYPHS: Record<NodeGlyph, Component> = {
  communities: CommunitiesGlyph,
  rekindle: () => <BrandGlyph glyph="rekindle" />,
  rekindleMarkSmall: () => <BrandGlyph glyph="rekindleMarkSmall" />,
  rekindleWordmark: () => <BrandGlyph glyph="rekindleWordmark" />,
  windowClose: () => <WindowGlyph d="M6 6l12 12M18 6L6 18" />,
  windowMinimize: () => <WindowGlyph d="M5 18h14" />,
  windowMaximize: () => <WindowGlyph d="M5 5h14v14H5z" />,
};

/** A built-in glyph, sized by its box. */
const NodeGlyphView: Component<{ glyph: NodeGlyph }> = (props) => (
  <Dynamic component={NODE_GLYPHS[props.glyph]} />
);

export default NodeLabelView;
