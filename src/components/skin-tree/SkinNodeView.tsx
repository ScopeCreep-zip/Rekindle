// Renders served skin nodes and their children, including their labels and interactions.
import type { JSX } from "@solidjs/web";
import { Dynamic } from "@solidjs/web";
import {
  type Component,
  createMemo,
  For,
  Match,
  onSettled,
  Show,
  Switch,
  useContext,
} from "solid-js";
import type {
  EngineMenu,
  MenuItem,
  ShellNode,
  SkinAction,
  SlotKey,
  ViewKey,
} from "../../ipc/commands/dto_skin_tree";
import { skinSignals } from "../../stores/skin-signals.store";
import AdArea from "./AdArea";
import { fitChatTitle } from "./chat_area";
import NodeLabelView, { ServedLabel } from "./NodeLabelView";
import {
  actionAttr,
  holdsControls,
  holdsNonMenuControls,
  insetStyle,
  isPointer,
  keyPressRuns,
  popupTargets,
  pressAction,
  rightMenu,
  roleAttr,
  runsOf,
  type PointerEvent as SkinPointerEvent,
} from "./nodeQueries";
import { InBar, PackContextMenu, PackMenu, PackMenuBar, type SkinMenuAttrs } from "./PackMenus";
import { artVars } from "./reflow";
import { SlotTarget } from "./slots";
import { buttonName, hostMenuName, LabelsAbove, TreeCtx } from "./tree_context";

/** One node, as the served role draws it and its triggers drive it
 *  (design §2.4, §2.6). */
const SkinNodeView: Component<{ node: ShellNode }> = (props) => {
  const tree = useContext(TreeCtx);
  const n = (): ShellNode => props.node;
  const role = (): ShellNode["role"] => props.node.role;
  const press = (): SkinAction | undefined => pressAction(n());
  const above = useContext(LabelsAbove);
  const fx = () => tree.state.nodes[n().id];
  // Reflowed (ADR 0024): the Host's label and art for this node, drawn in flow.
  const served = () => tree.served()?.get(n().id);
  const art = () => artVars(served()?.art);
  const label = () => {
    const show = served()?.show;
    return !show || show === "text" || show === "icon" ? n().label : undefined;
  };
  // An unfocused window can show Disabled art while controls remain usable.
  const actionRefusal = createMemo(() => {
    for (const trigger of n().triggers ?? []) {
      if (!isPointer(trigger.on)) continue;
      const reason = tree.actionRefusal(trigger.run);
      if (reason !== undefined) return reason;
    }
    return undefined;
  });
  const disabled = (): boolean =>
    actionRefusal() !== undefined ||
    n().disabledReason !== undefined ||
    (fx()?.state === "disabled" && fx()?.cause !== "windowInactive");
  /** The Host's words for why this node is refused (plan CR1). */
  const disabledReason = (): string | undefined => {
    const cause = fx()?.cause;
    return (
      actionRefusal() ??
      n().disabledReason ??
      (cause && cause !== "windowInactive" ? skinSignals()?.disabledReasons[cause] : undefined)
    );
  };
  const slotKey = (): SlotKey | undefined => {
    const r = role();
    return r.kind === "slot" ? r.key : undefined;
  };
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
  const fire = (on: SkinPointerEvent, e: Event): void => {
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
    (press() !== undefined || (role().kind === "button" && n().disabledReason !== undefined)) &&
    !role().kind.startsWith("menu") &&
    role().kind !== "drag" &&
    !drags() &&
    !holdsControls(n());
  // Inside a menu bar every element is a menu title or presentational
  // (ARIA menubar's required owned elements).
  const inBar = useContext(InBar);

  const attrs: SkinMenuAttrs = {
    get "data-skin-node"() {
      return n().id;
    },
    get "data-skin-role"() {
      return roleAttr(n());
    },
    get "data-skin-action"() {
      return actionAttr(press());
    },
    get "data-skin-popup-target"() {
      return popupTargets(n());
    },
    get "data-skin-on"() {
      return listens() || (n().disabledReason !== undefined || inputRole() ? "input" : undefined);
    },
    get "data-state"() {
      return actionRefusal() !== undefined || n().disabledReason !== undefined
        ? "disabled"
        : fx()?.state;
    },
    // Why the node shows its Disabled art: a refusal's cause, or
    // `windowInactive` (the pack's unfocused-window look).
    get "data-state-cause"() {
      if (actionRefusal() !== undefined) return "communityMembership";
      return n().disabledReason === undefined && fx()?.state === "disabled"
        ? fx()?.cause
        : undefined;
    },
    // A text field's served inset (plan SK5): its text keeps clear of the
    // pack's controls laid over it.
    get style() {
      const inset = insetStyle(n());
      return inset || art() ? { ...inset, ...art() } : undefined;
    },
    get "data-reflow-show"() {
      return served()?.show;
    },
    get "data-reflow-art"() {
      return art() ? "" : undefined;
    },
    get "aria-disabled"() {
      return disabled() ? "true" : undefined;
    },
    get "aria-description"() {
      return disabled() ? disabledReason() : undefined;
    },
    get "data-disabled-by"() {
      if (disabled()) return n().disabledBy ?? "shell";
      return slotKey() === "chatSend" ? n().disabledBy : undefined;
    },
    get title() {
      return disabled() ? disabledReason() : undefined;
    },
    get hidden() {
      return hidden() || undefined;
    },
    onPointerDown: (e: PointerEvent) => fire(e.button === 2 ? "rightDown" : "leftDown", e),
    onClick: (e: MouseEvent) => fire("click", e),
    onDblClick: (e: MouseEvent) => fire("doubleClick", e),
    onContextMenu: (e: MouseEvent) => fire("rightClick", e),
  };
  // The same attributes (getters kept, so they stay reactive) plus a
  // button's role, focus, name and keyboard press.
  const buttonAttrs: SkinMenuAttrs = Object.defineProperties(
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
      get: () => buttonName(n(), press(), tree),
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

  const labelsForChildren = createMemo(() => {
    const text = label();
    return text ? [...above(), text.text] : above();
  });
  const visibleLabel = () => {
    const text = label();
    return text && !(served() && above().includes(text.text)) ? text : undefined;
  };
  const children = (): JSX.Element => (
    <>
      <LabelsAbove value={labelsForChildren}>
        <Children node={n()} />
      </LabelsAbove>
      <Show when={visibleLabel()}>
        {(visible) => <NodeLabelView label={visible()} authored={!served()} />}
      </Show>
      <Show when={!label() ? served() : undefined}>{(s) => <ServedLabel served={s()} />}</Show>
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
  const runItem = (item: MenuItem, opener?: HTMLElement): void =>
    tree.run(n().id, item.run, opener);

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
            name={hostMenuName(n(), press())}
            items={tree.menus(menu())}
            run={runItem}
            refusal={tree.actionRefusal}
            draw={children}
          />
        )}
      </Match>
      <Match when={ctxMenu()}>
        {(menu) => (
          <PackContextMenu
            attrs={pressable() ? buttonAttrs : attrs}
            name={n().menuNames?.[menu()]}
            items={tree.menus(menu())}
            run={runItem}
            refusal={tree.actionRefusal}
            draw={children}
          />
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
      <Match when={slotKey()} keyed>
        {(key) => (
          <SlotTarget slot={key} attrs={attrs}>
            {children()}
          </SlotTarget>
        )}
      </Match>
      {/* The chat window's title in the pack's font and colour: the
       *  conversation title the Host serves this window, never pack words. */}
      <Match when={role().kind === "chatTitle"}>
        <ChatTitle attrs={attrs} title={tree.chatTitle()}>
          {children()}
        </ChatTitle>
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

const ChatTitle: Component<{ attrs: SkinMenuAttrs; title: string; children: JSX.Element }> = (
  props
) => {
  let element: HTMLDivElement | undefined;
  onSettled(() => (element ? fitChatTitle(element) : undefined));
  return (
    <div {...props.attrs} title={props.title} ref={element}>
      {props.children}
      <span class="skin-chat-title">{props.title}</span>
    </div>
  );
};

const Children: Component<{ node: ShellNode }> = (props) => {
  const tree = useContext(TreeCtx);
  // Grips have their own place in compact layout. Decorative leaves are omitted.
  return (
    <For
      each={(props.node.children ?? []).filter(
        (c) => !tree.elsewhere(c.id) && tree.served()?.get(c.id)?.show !== "none"
      )}
    >
      {(c) => <SkinNodeView node={c} />}
    </For>
  );
};

export default SkinNodeView;
