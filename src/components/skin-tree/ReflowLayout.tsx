import { type Component, For, type JSX, Show } from "solid-js";
import type { ShellNode } from "../../ipc/commands/dto_skin_tree";
import type { Flow } from "./reflow";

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
  return (
    <div class="skin-reflow" {...props.attrs}>
      <div class="skin-reflow-body">
        <For each={props.flow.sections}>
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
