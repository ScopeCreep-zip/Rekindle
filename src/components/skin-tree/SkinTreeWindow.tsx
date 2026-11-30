import {
  type Component,
  createContext,
  createEffect,
  createMemo,
  createSignal,
  For,
  type JSX,
  Match,
  on,
  onCleanup,
  Show,
  Switch,
  untrack,
  useContext,
} from "solid-js";
import { createStore, produce } from "solid-js/store";
import { Dynamic } from "solid-js/web";
import { handleOpenDocs, openSettingsTab } from "../../actions/app_menu.actions";
import { dispatchSkinAction, registerShellRunner } from "../../actions/skin.actions";
import { skinLayoutMode } from "../../hooks/skin_layout";
import { shownSkin } from "../../hooks/useSkin";
import type { SkinSignalSet } from "../../ipc/commands/dto_skin_run";
import type {
  EngineMenu,
  MenuItem,
  ReflowNode,
  ShellNode,
  SkinAction,
  SkinShell,
  SlotKey,
  ViewKey,
} from "../../ipc/commands/dto_skin_tree";
import { skinSignals } from "../../stores/skin-signals.store";
import { actionLabel } from "../../utils/skin_action_words";
import AdArea from "./AdArea";
import NodeLabelView from "./NodeLabelView";
import {
  actionAttr,
  hasFriendsView,
  holdsControls,
  holdsNonMenuControls,
  isPointer,
  keyPressRuns,
  type PointerEvent,
  parents,
  pressAction,
  rightMenu,
  roleAttr,
  runsOf,
} from "./nodeQueries";
import { InBar, PackContextMenu, PackMenu, PackMenuBar } from "./PackMenus";
import ReflowLayout from "./ReflowLayout";
import { artVars, flowOf } from "./reflow";
import {
  applyTreeOp,
  fired,
  pageView,
  type StateCause,
  signalFlags,
  type TreeState,
} from "./signalEffects";
import { useSlotRegister } from "./slots";
import { hostMenuName, LabelsAbove, TreeCtx, useTree } from "./tree_context";
import { initialFire, keepPlace, placeKey, recordUi, restorePlace, restoreUi } from "./tree_memory";
import type { TreePieces } from "./tree_pieces";

/** One node, as the served role draws it and its triggers drive it
 *  (design §2.4, §2.6). */
const SkinNodeView: Component<{ node: ShellNode }> = (props) => {
  const tree = useTree();
  const n = (): ShellNode => props.node;
  const role = (): ShellNode["role"] => props.node.role;
  const press = (): SkinAction | undefined => pressAction(n());
  const above = useContext(LabelsAbove);
  const fx = () => tree.state.nodes[n().id];
  // Reflowed (ADR 0024): the Host's label and art for this node, drawn in flow.
  const served = () => tree.served()?.get(n().id);
  // Drawn once (ADR 0024 reflow): a node that holds others is a backdrop the
  // authored layout placed controls over, so only a node with none draws
  // art; one with its own label shows the label, not the art's baked word.
  const art = () => (!n().label && !n().children?.length ? artVars(served()?.art) : undefined);
  /** Refused (plan CR1): in its Disabled art for a refusal, so not
   *  pressable, and saying why. The pack's unfocused-window look draws the
   *  same art (`windowInactive`) on a node that stays pressable (lead
   *  ruling): an inactive window's caption buttons still work. */
  const disabled = (): boolean => fx()?.state === "disabled" && fx()?.cause !== "windowInactive";
  /** The Host's words for why this node is refused (plan CR1). */
  const disabledReason = (): string | undefined => {
    const cause = fx()?.cause;
    return cause && cause !== "windowInactive" ? skinSignals()?.disabledReasons[cause] : undefined;
  };
  const slotKey = (): SlotKey | undefined => {
    const r = role();
    return r.kind === "slot" ? r.key : undefined;
  };
  const registerSlot = useSlotRegister();
  const viewKey = (): ViewKey | undefined => {
    const r = role();
    return r.kind === "view" || r.kind === "buttonRow" ? r.key : undefined;
  };
  /** Off its control group's shown page (the pack's own paging). */
  const offPage = (): boolean => {
    const p = tree.parent.get(n().id);
    if (p?.controlGroup === undefined) return false;
    // A page of its own group pages nothing: Symbiosis's FriendsButtonBar is
    // page 0 of TabsButtonsContainer's group 1 and carries group 1 too, and
    // paging its buttons by it left only its first (Chat) shown, Add Friend,
    // Info and Join hidden.
    if (tree.parent.get(p.id)?.controlGroup === p.controlGroup) return false;
    return (p.children ?? []).indexOf(n()) !== (tree.state.pages[p.controlGroup] ?? 0);
  };
  const offView = (): boolean => {
    const s = n().showsWith;
    const v = viewKey();
    return (s !== undefined && s !== tree.state.view) || (v !== undefined && v !== tree.state.view);
  };
  const hidden = (): boolean => fx()?.hidden === true || offPage() || offView();
  const listens = (): string =>
    (n().triggers ?? [])
      .map((t) => t.on)
      .filter(isPointer)
      .map((on) => on.kind)
      .join(" ");
  const inputRole = (): boolean =>
    [
      "nameField",
      "statusText",
      "statusList",
      "menuBar",
      "views",
      "view",
      "adArea",
      "infoView",
    ].includes(role().kind);

  /** This node takes a pointer event only when it is the nearest node
   *  that listens (a press on a button is never its frame's window drag). */
  const mine = (e: Event): boolean =>
    e.target instanceof Element && e.target.closest("[data-skin-on]") === e.currentTarget;
  // A served menu opens itself in its event (Kobalte, which must see the
  // event undisturbed); only a menu with no items yet goes to the Host.
  const opensItself = (a: SkinAction): boolean =>
    (a.kind === "menu" || a.kind === "contextMenu") && tree.menus(a.arg).length > 0;
  const fire = (on: PointerEvent, e: Event): void => {
    if (!mine(e) || disabled()) return;
    const runs = runsOf(n(), on, opensItself);
    if (runs.length === 0) return;
    if (on === "rightClick" || on === "rightDown") e.preventDefault();
    for (const a of runs) tree.run(n().id, a);
  };
  // A drag strip is the window's grip, not a control: its double-click
  // maximize and right-click menu are pointer shortcuts for the pack's own
  // buttons and menus. As a button it would hold those controls inside one
  // named "Maximize" (axe nested-interactive, label-content-name-mismatch)
  // and take a focus ring the size of the window.
  // A node holding other controls is no button either (Xfire Classic's
  // logo holds its window menu): a button may hold no control (axe
  // nested-interactive). Its pointer triggers still run.
  // Any node that drags the window on a press is a grip like a drag strip,
  // whatever its role (SpaceCowboy's frame pieces are decor with leftDown →
  // dragWindow and doubleClick → maximize): it rendered as a "Maximize"
  // button, a target and a focus stop the size of the frame.
  const drags = (): boolean => (n().triggers ?? []).some((t) => t.run.kind === "dragWindow");
  const pressable = (): boolean =>
    press() !== undefined &&
    !role().kind.startsWith("menu") &&
    role().kind !== "drag" &&
    !drags() &&
    !holdsControls(n());
  // Inside a menu bar every element is a menu title or presentational
  // (ARIA menubar's required owned elements).
  const inBar = useContext(InBar);

  const attrs: Record<string, unknown> = {
    get "data-skin-node"() {
      return n().id;
    },
    get "data-skin-role"() {
      return roleAttr(n());
    },
    get "data-skin-action"() {
      return actionAttr(press());
    },
    get "data-skin-on"() {
      return listens() || (inputRole() ? "input" : undefined);
    },
    get "data-state"() {
      return fx()?.state;
    },
    // Why the node shows its Disabled art: a refusal's cause, or
    // `windowInactive` (the pack's unfocused-window look).
    get "data-state-cause"() {
      return fx()?.state === "disabled" ? fx()?.cause : undefined;
    },
    // A text field's served inset (plan SK5): its text keeps clear of the
    // pack's controls laid over it.
    get style() {
      const i = n().inset;
      const inset = i
        ? { "--field-inset-left": `${i.left}px`, "--field-inset-right": `${i.right}px` }
        : undefined;
      return inset || art() ? { ...inset, ...art() } : undefined;
    },
    get "data-reflow-art"() {
      return art() ? "" : undefined;
    },
    get "aria-disabled"() {
      return disabled() ? "true" : undefined;
    },
    // Why it is disabled, in the Host's words (plan CR1): the reason the
    // window's served `disabledReasons` gives for the trigger's cause; the
    // shell dims only a node with no disabled art of its own (`shell`).
    get "aria-description"() {
      return disabled() ? disabledReason() : undefined;
    },
    get "data-disabled-by"() {
      return disabled() ? n().disabledBy : undefined;
    },
    // The same words as the pointer's tooltip.
    get title() {
      return disabled() ? disabledReason() : undefined;
    },
    get hidden() {
      return hidden() || undefined;
    },
    onPointerDown: (e: PointerEvent & globalThis.PointerEvent) =>
      fire(e.button === 2 ? "rightDown" : "leftDown", e),
    onClick: (e: MouseEvent) => fire("click", e),
    onDblClick: (e: MouseEvent) => fire("doubleClick", e),
    onContextMenu: (e: MouseEvent) => fire("rightClick", e),
  };
  // The same attributes (getters kept, so they stay reactive) plus a
  // button's role, focus, name and keyboard press.
  const buttonAttrs: Record<string, unknown> = Object.defineProperties(
    {},
    Object.getOwnPropertyDescriptors(attrs)
  );
  Object.defineProperties(buttonAttrs, {
    role: { get: () => "button", enumerable: true },
    tabindex: { get: () => (hidden() ? undefined : 0), enumerable: true },
    // The words the node shows are its name (plan SK14, WCAG 2.5.3): a served
    // label names it, else its action; the label is also its tooltip, so words
    // the box cuts short read in full on hover (focus: skin-tree.css).
    "aria-label": {
      get: () =>
        hostMenuName(n(), press()) ?? n().label?.text ?? served()?.label ?? tree.label(press()!),
      enumerable: true,
    },
    // A refused button's tooltip is the Host's reason (plan CR1), as its
    // aria-description is; otherwise its label, read in full on hover.
    title: {
      get: () => (disabled() ? disabledReason() : undefined) ?? n().label?.text,
      enumerable: true,
    },
    class: { get: () => "skin-tree-button", enumerable: true },
    onKeyDown: {
      value: (e: KeyboardEvent) => {
        // The same actions, in the same order, as a click (keyPressRuns).
        if ((e.key === "Enter" || e.key === " ") && !disabled()) {
          e.preventDefault();
          for (const a of keyPressRuns(n(), opensItself)) tree.run(n().id, a);
        }
      },
      enumerable: true,
    },
  });

  const children = (): JSX.Element => (
    <>
      <LabelsAbove.Provider value={n().label ? [...above, n().label!.text] : above}>
        <Children node={n()} />
      </LabelsAbove.Provider>
      <Show when={n().label && !(tree.served() && above.includes(n().label!.text))}>
        <NodeLabelView label={n().label!} />
      </Show>
      {/* Reflowed, a node with neither art nor a label of its own shows the Host's flow label. */}
      <Show when={!n().label && !art() ? served()?.label : undefined}>
        {(text) => <span class="skin-reflow-label">{text()}</span>}
      </Show>
    </>
  );
  const menuOf = (): EngineMenu | undefined => {
    const a = press();
    return a && (a.kind === "menu" || a.kind === "contextMenu") && tree.menus(a.arg).length > 0
      ? a.arg
      : undefined;
  };
  const ctxMenu = (): EngineMenu | undefined => {
    const m = rightMenu(n());
    return m && tree.menus(m).length > 0 ? m : undefined;
  };
  const runItem = (item: MenuItem): void => tree.run(n().id, item.run);

  return (
    <Switch
      fallback={
        <div {...attrs} role={inBar ? "none" : undefined}>
          {children()}
        </div>
      }
    >
      <Match when={menuOf()}>
        {(menu) => (
          <PackMenu
            attrs={attrs}
            menu={menu()}
            name={hostMenuName(n(), press())}
            items={tree.menus(menu())}
            run={runItem}
          >
            {children()}
          </PackMenu>
        )}
      </Match>
      <Match when={ctxMenu()}>
        {(menu) => (
          <PackContextMenu
            attrs={pressable() ? buttonAttrs : attrs}
            name={n().menuNames?.[menu()]}
            items={tree.menus(menu())}
            run={runItem}
          >
            {children()}
          </PackContextMenu>
        )}
      </Match>
      <Match when={role().kind === "nameField" && tree.pieces.nameField}>
        {(NameField) => (
          <Dynamic component={NameField()} attrs={attrs} edit={tree.nameEdits()}>
            {children()}
          </Dynamic>
        )}
      </Match>
      {/* A bar holding other controls is no ARIA menubar (it may own only
       *  menu items): its titles are each their own one-menu bar. */}
      <Match when={role().kind === "menuBar" && !holdsNonMenuControls(n())}>
        <PackMenuBar attrs={attrs}>{children()}</PackMenuBar>
      </Match>
      <Match when={role().kind === "statusText" && tree.pieces.statusText}>
        {(StatusText) => <Dynamic component={StatusText()} attrs={attrs} />}
      </Match>
      <Match when={role().kind === "statusList" && tree.pieces.statusList}>
        {(StatusList) => (
          <Dynamic component={StatusList()} attrs={attrs}>
            {children()}
          </Dynamic>
        )}
      </Match>
      <Match when={role().kind === "adArea"}>
        <AdArea attrs={attrs}>{children()}</AdArea>
      </Match>
      <Match when={role().kind === "views"}>
        <div {...attrs} id="main-content" tabindex="-1">
          {children()}
          {!tree.hasFriendsView && <div class="skin-tree-view-content">{tree.views()}</div>}
        </div>
      </Match>
      {/* A place the pack lays for the shell's own content (plan SK17-2): the
       *  node registers itself; the chat's part mounts into it (slots.tsx). */}
      <Match when={slotKey()}>
        {(key) => (
          <div
            {...attrs}
            ref={(el) => {
              registerSlot?.(key(), el);
              onCleanup(() => registerSlot?.(key(), undefined));
            }}
          >
            {children()}
          </div>
        )}
      </Match>
      {/* The chat window's title in the pack's font and colour: the
       *  conversation title the Host serves this window, never pack words. */}
      <Match when={role().kind === "chatTitle"}>
        <div {...attrs} title={tree.chatTitle()}>
          {children()}
          <span class="skin-chat-title">{tree.chatTitle()}</span>
        </div>
      </Match>
      <Match when={role().kind === "view" && viewKey() === "friends"}>
        <div {...attrs}>
          {children()}
          <div class="skin-tree-view-content">{tree.views()}</div>
        </div>
      </Match>
      {/* A pack's InfoView (its Info popup or an inline pane, plan E7.15 IV5): the
       *  Host's Infoview for what this window's launcher has selected. */}
      <Match when={role().kind === "infoView" && tree.pieces.infoView}>
        {(infoView) => (
          <div {...attrs}>
            {children()}
            <div class="skin-tree-view-content">{infoView()()}</div>
          </div>
        )}
      </Match>
      <Match when={role().kind === "view" && viewKey() === "communities"}>
        <div {...attrs}>
          {children()}
          <div class="skin-tree-view-content">{tree.communities()}</div>
        </div>
      </Match>
      <Match when={role().kind === "view" && viewKey() === "servers" && tree.pieces.servers}>
        {(servers) => (
          <div {...attrs}>
            {children()}
            <div class="skin-tree-view-content">{servers()()}</div>
          </div>
        )}
      </Match>
      <Match when={role().kind === "view" && viewKey() === "files" && tree.pieces.files}>
        {(files) => (
          <div {...attrs}>
            {children()}
            <div class="skin-tree-view-content">
              {files()(() => tree.run(n().id, { kind: "openDownload" }))}
            </div>
          </div>
        )}
      </Match>
      <Match when={pressable()}>
        <div {...buttonAttrs}>{children()}</div>
      </Match>
      {/* Art is hidden from assistive tech, unless it holds a control
       *  (a control under aria-hidden is unreachable, axe aria-hidden-focus). */}
      <Match
        when={
          (role().kind === "logo" || role().kind === "part" || role().kind === "decor") &&
          !holdsControls(n())
        }
      >
        <div {...attrs} aria-hidden="true">
          {children()}
        </div>
      </Match>
    </Switch>
  );
};

const Children: Component<{ node: ShellNode }> = (props) => {
  const tree = useTree();
  // Reflowed, a node drawn in its own place (a grip) is not drawn again here.
  return (
    <For each={(props.node.children ?? []).filter((c) => !tree.elsewhere(c.id))}>
      {(c) => <SkinNodeView node={c} />}
    </For>
  );
};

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
  /** The window-only parts this window draws (none for a chat window). */
  pieces?: TreePieces;
}> = (props) => {
  // ADR 0024 §2: the view, pages, focus and scroll survive a new root (a
  // layout flip, or a mount for a re-served shell): tree_memory.ts.
  const place = placeKey(shownSkin(), props.shell.window, props.shell.popup?.name);
  const start = restorePlace(place, props.shell.root);
  const [state, setState] = createStore<TreeState>(start.state);
  createEffect(() => keepPlace(place, { nodes: {}, view: state.view, pages: { ...state.pages } }));
  onCleanup(recordUi(place));
  const [nameEdits, setNameEdits] = createSignal(0);
  const root = (): ShellNode[] => props.shell.root;

  const treeOp = (node: string, action: SkinAction, cause?: StateCause): boolean => {
    let done = false;
    setState(produce((s) => (done = applyTreeOp(s, node, action, root(), cause))));
    return done;
  };
  const run = (node: string, action: SkinAction): void => {
    if (!treeOp(node, action)) void dispatchSkinAction(node, action);
  };

  // The pack's state triggers, run on their events (a signal turning on,
  // a view being shown), in document order.
  let before: { set: SkinSignalSet | null; view: ViewKey } | null = null;
  createEffect(() => {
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
          return treeOp(node, { kind: op.kind, arg: op.arg } as SkinAction);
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
  // ADR 0024: below the pack's validated extent native serves `reflowed`;
  // the same tree then stands in flow by the Host's sections.
  const flow = createMemo(() => {
    const reflow = props.shell.reflow;
    return skinLayoutMode() === "reflowed" && reflow
      ? flowOf(reflow, props.shell.root, parent())
      : undefined;
  });
  // Each new root (this mount, a flip) gets the recorded focus and scroll back.
  createEffect(on(flow, () => queueMicrotask(() => restoreUi(place))));
  // The tree's signal state, as the real-app suite reads it, in both modes.
  const signalAttrs = (): Record<string, string> => ({
    "data-skin-signals": skinSignals() ? "live" : "none",
    "data-skin-signal-on": signalFlags(skinSignals()),
    "data-skin-cannot": skinSignals()?.cannot.join(" ") ?? "",
  });

  return (
    <TreeCtx.Provider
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
      {/* Whether this window's signal sets have started arriving: the
       *  pack's state art is applied from them, so the real-app suite
       *  waits for "live" before reading a button's state. The set itself,
       *  as the Host served it (its true flags and what it cannot do), so
       *  a node's state can be read against the signals that drove it. */}
      <Show
        when={flow()}
        fallback={
          <div class="skin-tree" {...signalAttrs()}>
            <For each={props.shell.root}>{(node) => <SkinNodeView node={node} />}</For>
          </div>
        }
      >
        {(f) => (
          <ReflowLayout
            flow={f()}
            strips={props.shell.reflow?.strips ?? []}
            node={(node) => <SkinNodeView node={node} />}
            attrs={signalAttrs()}
          />
        )}
      </Show>
    </TreeCtx.Provider>
  );
};

export default SkinTreeWindow;
