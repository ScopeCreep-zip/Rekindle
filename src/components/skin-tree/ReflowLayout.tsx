import { type Component, For, type JSX, Show } from "solid-js";
import type { ReflowSection, ShellNode } from "../../ipc/commands/dto_skin_tree";
import SkinFrame from "../common/SkinFrame";
import type { Flow } from "./reflow";

/** The sections the title row lays together. */
const TITLE_ROW = new Set<ReflowSection>(["title", "controls"]);

/**
 * A skin's window reflowed (ADR 0024): its controls in the Host's semantic
 * sections, in served order, on the pack's ground, one vertical scroll,
 * every control kept. Each item is the same node the authored tree draws
 * (`node`), so its role, triggers, paging, signals and refusals are the
 * same; only its placement is the flow's. The frame's resize edges stay as
 * grips on the rectangular window.
 */
const ReflowLayout: Component<{
  flow: Flow;
  node: (n: ShellNode) => JSX.Element;
  /** The tree root's signal attributes, as the authored tree carries them. */
  attrs: Record<string, string>;
}> = (props) => {
  const of = (section: ReflowSection): ShellNode[] =>
    props.flow.sections.find((s) => s.section === section)?.nodes ?? [];
  const title = () => of("title");
  const controls = () => of("controls");
  return (
    <div class="skin-reflow" {...props.attrs}>
      <SkinFrame />
      <div class="skin-reflow-body">
        {/* The title row: its titles wrap, its window controls stay at the end of its first line. */}
        <Show when={title().length > 0 || controls().length > 0}>
          <div class="skin-reflow-titlebar">
            <div class="skin-reflow-section" data-reflow-section="title">
              <For each={title()}>{(n) => props.node(n)}</For>
            </div>
            <Show when={controls().length > 0}>
              <div class="skin-reflow-section" data-reflow-section="controls">
                <For each={controls()}>{(n) => props.node(n)}</For>
              </div>
            </Show>
          </div>
        </Show>
        <For each={props.flow.sections.filter((s) => !TITLE_ROW.has(s.section))}>
          {(s) => (
            <Show when={s.nodes.length > 0}>
              <div class="skin-reflow-section" data-reflow-section={s.section}>
                <For each={s.nodes}>{(n) => props.node(n)}</For>
              </div>
            </Show>
          )}
        </For>
      </div>
      <For each={props.flow.grips}>
        {(g) => (
          <div class="skin-reflow-grip" data-reflow-edge={g.edge}>
            {props.node(g.node)}
          </div>
        )}
      </For>
    </div>
  );
};

export default ReflowLayout;
