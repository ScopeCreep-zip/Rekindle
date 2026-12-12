import { type Component, For, type JSX, Show } from "solid-js";
import type { ReflowSection } from "../../ipc/commands/dto_skin_reflow";
import type { ShellNode, SkinShell } from "../../ipc/commands/dto_skin_tree";
import SkinFrame from "../common/SkinFrame";
import type { Flow } from "./reflow";

/** The sections the title row lays together. */
const TITLE_ROW = new Set<ReflowSection>(["title", "controls"]);

/** The sections laid within the kept frame stacks (`reflow_rows::Flow::stacked`). */
const STACKED = new Set<ReflowSection>([...TITLE_ROW, "tabs", "actions"]);

/**
 * A skin's window reflowed (ADR 0024): its controls in the Host's semantic
 * sections, in served order, on the pack's ground, one vertical scroll,
 * every control kept. Each item is the same node the authored tree draws
 * (`node`), so its role, triggers, paging, signals and refusals are the
 * same; only its placement is the flow's. The frame's resize edges stay as
 * grips on the rectangular window. The pack's kept frame rows
 * (`flow.stacks`) hold the title row and tabs (the head) and the actions
 * (the foot); the content and composer lie between them, never over a kept
 * row's art.
 */
const ReflowLayout: Component<{
  flow: Flow;
  window: SkinShell["window"];
  node: (n: ShellNode) => JSX.Element;
  /** The tree root's signal attributes, as the authored tree carries them. */
  attrs: Record<string, string>;
}> = (props) => {
  const of = (section: ReflowSection): ShellNode[] =>
    props.flow.sections.find((s) => s.section === section)?.nodes ?? [];
  const sharedFooter = () => props.flow.tight && props.window !== "main";
  const title = () => of("title");
  const controls = () => of("controls");
  const stacks = (): JSX.CSSProperties => ({
    "--reflow-head": `${props.flow.stacks?.head ?? 0}px`,
    "--reflow-foot": `${props.flow.stacks?.foot ?? 0}px`,
    // The Host's minimum for the scrolling content (skin-reflow.css).
    "--reflow-content-min":
      props.flow.contentMin === undefined ? undefined : `${props.flow.contentMin}px`,
  });
  const section = (s: { section: ReflowSection; nodes: ShellNode[] }): JSX.Element => (
    <Show when={s.nodes.length > 0}>
      <div class="skin-reflow-section" data-reflow-section={s.section}>
        <For each={s.nodes}>{(n) => props.node(n)}</For>
      </div>
    </Show>
  );
  const actions = () => (
    <div class="skin-reflow-foot">{section({ section: "actions", nodes: of("actions") })}</div>
  );
  return (
    <div
      class="skin-reflow"
      {...props.attrs}
      data-reflow-tight={props.flow.tight ? "" : undefined}
      style={stacks()}
    >
      <SkinFrame />
      <div class="skin-reflow-body">
        <div class="skin-reflow-head">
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
          {section({ section: "tabs", nodes: of("tabs") })}
        </div>
        <For
          each={props.flow.sections.filter(
            (s) => !STACKED.has(s.section) && !(sharedFooter() && s.section === "composer")
          )}
        >
          {section}
        </For>
        <Show when={sharedFooter()} fallback={actions()}>
          <div class="skin-reflow-foot">
            {section({ section: "composer", nodes: [...of("composer"), ...of("actions")] })}
          </div>
        </Show>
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
