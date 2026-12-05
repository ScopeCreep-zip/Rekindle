import type { JSX } from "@solidjs/web";
import {
  type Component,
  createEffect,
  createMemo,
  createSignal,
  createStore,
  createTrackedEffect,
  For,
  onCleanup,
  Show,
  untrack,
} from "solid-js";
import { handleOpenDocs, openSettingsTab } from "../../actions/app_menu.actions";
import { dispatchSkinAction, registerShellRunner } from "../../actions/skin.actions";
import { skinLayoutMode, skinLayoutWidth } from "../../hooks/skin_layout";
import { shownSkin } from "../../hooks/useSkin";
import type { SkinSignalSet } from "../../ipc/commands/dto_skin_run";
import type {
  EngineMenu,
  MenuItem,
  ShellNode,
  SkinAction,
  SkinShell,
  ViewKey,
} from "../../ipc/commands/dto_skin_tree";
import { skinSignals } from "../../stores/skin-signals.store";
import { actionLabel } from "../../utils/skin_action_words";
import { hasFriendsView, parents } from "./nodeQueries";
import ReflowLayout from "./ReflowLayout";
import { flowOf } from "./reflow";
import SkinNodeView from "./SkinNodeView";
import {
  applyTreeOp,
  fired,
  pageView,
  type StateCause,
  signalFlags,
  type TreeState,
} from "./signalEffects";
import { TreeCtx } from "./tree_context";
import { initialFire, keepPlace, placeKey, recordUi, restorePlace, restoreUi } from "./tree_memory";
import type { TreePieces } from "./tree_pieces";

/**
 * The window as the skin's component tree (plan SK2-S2, SK2-A5; design
 * §2.6): one element per served node, nested in the pack's document order.
 * Every box comes from the Host's rules under `.skin-tree`; what a node
 * does is its triggers, run through the one dispatcher.
 */
const SkinTreeWindow: Component<{
  shell: SkinShell;
  views: () => JSX.Element;
  communities: () => JSX.Element;
  /** A chat window's conversation title, for its `chatTitle` node. */
  chatTitle?: () => string;
  /** The Host's departure notice, when this window has received one. */
  leftReason?: () => string | undefined;
  /** The window-only parts this window draws (none for a chat window). */
  pieces?: TreePieces;
}> = (props) => {
  // ADR 0024 §2: the view, pages, focus and scroll survive a new root (a
  // layout flip, or a mount for a re-served shell): tree_memory.ts.
  const { place, start } = untrack(() => {
    const { window, popup, root } = props.shell;
    const place = placeKey(shownSkin(), window, popup?.name);
    return { place, start: restorePlace(place, root) };
  });
  const [state, setState] = createStore<TreeState>(start.state);
  createTrackedEffect(() => {
    keepPlace(place, { nodes: {}, view: state.view, pages: { ...state.pages } });
  });
  onCleanup(recordUi(place));
  const [nameEdits, setNameEdits] = createSignal(0);
  const root = (): ShellNode[] => props.shell.root;

  const treeOp = (node: string, action: SkinAction, cause?: StateCause): boolean => {
    let done = false;
    setState((s) => {
      done = applyTreeOp(s, node, action, root(), cause);
    });
    return done;
  };
  const actionRefusal = (action: SkinAction): string | undefined => {
    const refusal = skinSignals()?.communityActionRefusal;
    return refusal?.actions.some((blocked) => blocked.kind === action.kind)
      ? (props.leftReason?.() ?? refusal.reason)
      : undefined;
  };
  const run = (node: string, action: SkinAction, opener?: HTMLElement): void => {
    if (actionRefusal(action) !== undefined || treeOp(node, action)) return;
    const view = state.view === "pictures" ? "screenshots" : state.view;
    void dispatchSkinAction(node, action, view, opener);
  };

  // The pack's state triggers, run on their events (a signal turning on,
  // a view being shown), in document order.
  let before: { set: SkinSignalSet | null; view: ViewKey } | null = null;
  createTrackedEffect(() => {
    const now = { set: skinSignals(), view: state.view };
    if (!now.set) return;
    untrack(() => {
      // A resumed root's first fire keeps its place (tree_memory initialFire).
      const run = initialFire(fired(root(), before, now), start.resumed && !before);
      for (const f of run) treeOp(f.node, f.run, f.cause);
      before = { set: now.set, view: state.view };
    });
  });

  // The operations the Host hands back that act on this tree.
  onCleanup(
    registerShellRunner((op, node) => {
      switch (op.kind) {
        case "setState":
        case "showTile":
        case "hideTile":
        case "groupPage":
          // A page is handled once set, views or not (false is for a press).
          return treeOp(node, op as SkinAction) || op.kind === "groupPage";
        case "showView":
          if (treeOp(node, { kind: "showView", arg: op.arg })) return true;
          if (op.arg === "options") {
            openSettingsTab("application");
            return true;
          }
          if (op.arg === "help") {
            handleOpenDocs();
            return true;
          }
          return false;
        case "editName":
          setNameEdits((c) => c + 1);
          return true;
        default:
          return false;
      }
    })
  );

  const menus = (menu: EngineMenu): MenuItem[] =>
    props.shell.menus.menus.find((m) => m.menu === menu)?.items ?? [];
  const parent = createMemo(() => parents(props.shell.root));
  const flow = createMemo(() => {
    const reflow = props.shell.reflow;
    return skinLayoutMode() === "reflowed" && reflow
      ? flowOf(reflow, props.shell.root, parent())
      : undefined;
  });
  createEffect(flow, () => queueMicrotask(() => restoreUi(place)));
  const viewportWidth = () => {
    const width = skinLayoutWidth();
    return width === undefined ? undefined : `${width}px`;
  };
  // The tree's signal state, as the real-app suite reads it, in both modes.
  const signalAttrs = (): Record<string, string> => ({
    "data-skin-signals": skinSignals() ? "live" : "none",
    "data-skin-signal-on": signalFlags(skinSignals()),
    "data-skin-cannot": skinSignals()?.cannot.join(" ") ?? "",
  });

  return (
    <TreeCtx
      value={{
        views: props.views,
        communities: props.communities,
        pieces: props.pieces ?? {},
        chatTitle: () => props.chatTitle?.() ?? "",
        hasFriendsView: hasFriendsView(props.shell.root),
        state,
        get parent() {
          return parent();
        },
        menus,
        run,
        actionRefusal,
        nameEdits,
        label: (a) => {
          if (a.kind === "groupPage") {
            const v = pageView(props.shell.root, a.arg.group, a.arg.page);
            if (v) return `Show ${v.replace(/([A-Z])/g, " $1").toLowerCase()}`;
          }
          return actionLabel(a);
        },
        served: () => flow()?.served,
        elsewhere: (id) => flow()?.elsewhere.has(id) ?? false,
      }}
    >
      <Show
        when={flow()}
        fallback={
          <div
            class="skin-tree"
            style={{
              "--skin-viewport-width": props.shell.popup ? undefined : viewportWidth(),
            }}
            {...signalAttrs()}
          >
            <For each={props.shell.root}>{(node) => <SkinNodeView node={node} />}</For>
          </div>
        }
      >
        {(f) => (
          <ReflowLayout
            flow={f()}
            node={(node) => <SkinNodeView node={node} />}
            attrs={signalAttrs()}
          />
        )}
      </Show>
    </TreeCtx>
  );
};

export default SkinTreeWindow;
