import type { JSX } from "@solidjs/web";
import { Dynamic } from "@solidjs/web";
import { type Component, createSignal, onCleanup, Show } from "solid-js";
import type { NodeGlyph, NodeLabel, ReflowNode } from "../../ipc/commands/dto_skin_tree";
import { BrandGlyph } from "./BrandGlyphs";

function boxStyle(box: [number, number, number, number]): JSX.CSSProperties {
  return {
    "--label-x": `${box[0]}px`,
    "--label-y": `${box[1]}px`,
    "--label-w": `${box[2]}px`,
    "--label-h": `${box[3]}px`,
  };
}

/**
 * The words the Host serves on a node it placed (plan SK2-N4d): over the
 * node's art, centred in `cover` (filled with the skin's ground so the copied
 * art's own word is hidden) or in the whole box. Presses pass through to
 * the node; its accessible name stays the action's.
 */
const NodeLabelView: Component<{ label: NodeLabel; authored: boolean }> = (props) => {
  const cover = () => (props.label.cover ? boxStyle(props.label.cover) : undefined);
  const wordStyle = () => (props.authored ? props.label.style : undefined);
  const textStyle = (): JSX.CSSProperties | undefined => {
    const style = wordStyle();
    return style
      ? {
          ...boxStyle(style.textBox),
          "--label-size": `${style.sizePx}px`,
          "--label-weight": style.weight,
          "--label-color": style.color,
          "--label-align": style.align === "centre" ? "center" : "flex-start",
        }
      : cover();
  };
  return (
    <Show
      when={props.label.glyph}
      fallback={
        <>
          <Show when={wordStyle() && cover()}>
            {(style) => <span class="skin-node-label-cover" style={style()} aria-hidden="true" />}
          </Show>
          <FittedLabel label={props.label} style={textStyle()} hasTextBox={!!wordStyle()} />
        </>
      }
    >
      {(glyph) => (
        <span
          class="skin-node-label skin-node-glyph"
          data-cover={props.label.cover ? "" : undefined}
          style={cover()}
          title={props.label.text}
        >
          <NodeGlyphView glyph={glyph()} />
          <span class="sr-only">{props.label.text}</span>
        </span>
      )}
    </Show>
  );
};

// A word one size too wide for its box (SK5: "Rekindle" in Symbiosis's
// and Alloy's 44-45 px titles at 11 px) is drawn a size smaller; a box too
// narrow even then still ellipsizes. Measure the unbroken text without
// resetting its visible size in the resize callback.
const FittedLabel: Component<{
  label: NodeLabel;
  style?: JSX.CSSProperties;
  hasTextBox: boolean;
}> = (props) => {
  const [tight, setTight] = createSignal(false);
  let observer: ResizeObserver | undefined;
  onCleanup(() => observer?.disconnect());

  const fitText = (el: HTMLSpanElement): void => {
    observer = new ResizeObserver(() => {
      const text = el.firstElementChild;
      if (props.hasTextBox || !text || !el.clientWidth) return;
      const size = Number.parseFloat(getComputedStyle(text).fontSize);
      if (!(size > 0)) return;
      const normal = Math.min(11, props.label.cover ? props.label.cover[3] - 2 : 11);
      const range = el.ownerDocument.createRange();
      range.selectNodeContents(text);
      const naturalWidth = (range.getBoundingClientRect().width * normal) / size;
      setTight(naturalWidth > el.clientWidth + 0.5);
    });
    observer.observe(el);
  };

  return (
    <span
      class="skin-node-label"
      data-cover={props.label.cover && !props.hasTextBox ? "" : undefined}
      data-text-box={props.hasTextBox ? "" : undefined}
      data-tight={!props.hasTextBox && tight() ? "" : undefined}
      style={props.style}
      aria-hidden="true"
      ref={fitText}
    >
      <span class="skin-node-label-text">{props.label.text}</span>
    </span>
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
