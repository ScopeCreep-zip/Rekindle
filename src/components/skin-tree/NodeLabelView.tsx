import { type Component, createSignal, type JSX, onCleanup, Show } from "solid-js";
import { Dynamic } from "solid-js/web";
import type { ReflowNode } from "../../ipc/commands/dto_skin_reflow";
import type { NodeGlyph, NodeLabel } from "../../ipc/commands/dto_skin_tree";
import { BrandGlyph } from "./BrandGlyphs";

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
              data-tight={fit() === undefined ? undefined : ""}
              style={{ ...box(), "--label-fit": fit() === undefined ? undefined : `${fit()}px` }}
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
                <span class="skin-node-label" data-cover="" style={box()} aria-hidden="true" />
              </Show>
              <span
                class="skin-node-label"
                data-styled=""
                data-align={props.label.style?.align}
                data-tight={fit() === undefined ? undefined : ""}
                style={{
                  ...words(),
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
          style={box()}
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

/** The community mark (plan SK3): three people, in the current colour. */
const CommunitiesGlyph: Component = () => (
  <svg class="skin-node-glyph-svg" viewBox="0 0 24 24" aria-hidden="true">
    <circle cx="12" cy="7" r="3.2" fill="currentColor" />
    <path d="M6.5 19c0-3.2 2.5-5.6 5.5-5.6s5.5 2.4 5.5 5.6z" fill="currentColor" />
    <circle cx="5" cy="9.5" r="2.3" fill="currentColor" opacity="0.8" />
    <path
      d="M1 18.5c0-2.4 1.8-4.2 4-4.2 1 0 1.9.3 2.6.9-1.2 1-2 2.3-2.3 3.8z"
      fill="currentColor"
      opacity="0.8"
    />
    <circle cx="19" cy="9.5" r="2.3" fill="currentColor" opacity="0.8" />
    <path
      d="M23 18.5c0-2.4-1.8-4.2-4-4.2-1 0-1.9.3-2.6.9 1.2 1 2 2.3 2.3 3.8z"
      fill="currentColor"
      opacity="0.8"
    />
  </svg>
);

/**
 * Each built-in glyph's drawing (plan SK3, BR): the community icon in the
 * current colour, the Rekindle marks in theirs, centred in the node's box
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
