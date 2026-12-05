import { ContextMenu } from "@kobalte/core/context-menu";
import { DropdownMenu } from "@kobalte/core/dropdown-menu";
import { Menubar } from "@kobalte/core/menubar";
import type { JSX } from "@solidjs/web";
import { type Component, createContext, For, Show, useContext } from "solid-js";
import type { MenuItem } from "../../ipc/commands/dto_skin_tree";

export type SkinMenuAttrs = Record<string, unknown> &
  Pick<
    JSX.HTMLAttributes<HTMLElement>,
    | "hidden"
    | "title"
    | "role"
    | "tabindex"
    | "aria-disabled"
    | "aria-description"
    | "aria-label"
    | "class"
    | "onPointerDown"
    | "onClick"
    | "onDblClick"
    | "onKeyDown"
  > & {
    style?: JSX.CSSProperties;
    onContextMenu?: (event: MouseEvent) => void;
  };

/** Whether a menu sits inside the pack's menu bar (one Kobalte `Menubar`,
 *  so hover moves between open menus). */
export const InBar = createContext(false);

// Bind skin attributes explicitly at the Kobalte boundary. A reactive JSX
// spread creates a merge source that Kobalte also reads during setup.
/** The pack's `MenuBar` node: the menus' container. */
export const PackMenuBar: Component<{ attrs: SkinMenuAttrs; children: JSX.Element }> = (props) => (
  <Menubar
    class="skin-menubar"
    data-skin-node={props.attrs["data-skin-node"]}
    data-skin-role={props.attrs["data-skin-role"]}
    data-skin-action={props.attrs["data-skin-action"]}
    data-skin-popup-target={props.attrs["data-skin-popup-target"]}
    data-skin-on={props.attrs["data-skin-on"]}
    data-state={props.attrs["data-state"]}
    data-state-cause={props.attrs["data-state-cause"]}
    data-reflow-show={props.attrs["data-reflow-show"]}
    data-reflow-art={props.attrs["data-reflow-art"]}
    data-disabled-by={props.attrs["data-disabled-by"]}
    aria-disabled={props.attrs["aria-disabled"]}
    aria-description={props.attrs["aria-description"]}
    style={props.attrs.style}
    title={props.attrs.title}
    hidden={props.attrs.hidden}
    onPointerDown={props.attrs.onPointerDown}
    onClick={props.attrs.onClick}
    onDblClick={props.attrs.onDblClick}
    onContextMenu={props.attrs.onContextMenu}
  >
    <InBar value={true}>{props.children}</InBar>
  </Menubar>
);

/** The served items of one engine menu (the Host's `MenuRegistry`), each
 *  run through the window's dispatcher. */
const BarItems: Component<{
  items: MenuItem[];
  select: (item: MenuItem) => void;
  refusal: MenuProps["refusal"];
  onEscape?: () => void;
}> = (props) => (
  <Menubar.Portal>
    <Menubar.Content class="menu-dropdown" onEscapeKeyDown={props.onEscape}>
      <For each={props.items}>
        {(item) => (
          <>
            <Show when={item.apart}>
              <Menubar.Separator class="menu-dropdown-separator" />
            </Show>
            <Menubar.Item
              class={[
                "menu-dropdown-item",
                item.danger && "menu-dropdown-item-danger",
                props.refusal(item.run) !== undefined && "menu-dropdown-item-disabled",
              ]}
              disabled={props.refusal(item.run) !== undefined}
              aria-description={props.refusal(item.run)}
              title={props.refusal(item.run)}
              onSelect={() => props.select(item)}
            >
              {item.label}
            </Menubar.Item>
          </>
        )}
      </For>
    </Menubar.Content>
  </Menubar.Portal>
);

interface MenuProps {
  attrs: SkinMenuAttrs;
  /**
   * The Host's accessible name for this menu (s54combat
   * `ShellNode.menuNames`); the words drawn, if any, are the node's own
   * label (NodeLabelView), served separately.
   */
  name: string | undefined;
  items: MenuItem[];
  run: (item: MenuItem, opener?: HTMLElement) => void;
  refusal: (action: MenuItem["run"]) => string | undefined;
  draw: () => JSX.Element;
}

/** A title in a menubar or the pack's own stand-alone menu button. */
export const PackMenu: Component<MenuProps> = (props) => {
  const inBar = useContext(InBar);
  const Root = inBar ? Menubar.Menu : DropdownMenu;
  const Trigger = inBar ? Menubar.Trigger : DropdownMenu.Trigger;
  let trigger: HTMLElement | undefined;
  let selected: MenuItem | undefined;
  return (
    <Root
      modal={false}
      onOpenChange={(open) => {
        if (open || !selected) return;
        const item = selected;
        selected = undefined;
        queueMicrotask(() => props.run(item, trigger));
      }}
    >
      <Trigger
        ref={(el) => {
          trigger = el;
        }}
        class="skin-menu"
        data-skin-node={props.attrs["data-skin-node"]}
        data-skin-role={props.attrs["data-skin-role"]}
        data-skin-action={props.attrs["data-skin-action"]}
        data-skin-popup-target={props.attrs["data-skin-popup-target"]}
        data-skin-on={props.attrs["data-skin-on"]}
        data-state={props.attrs["data-state"]}
        data-state-cause={props.attrs["data-state-cause"]}
        data-reflow-show={props.attrs["data-reflow-show"]}
        data-reflow-art={props.attrs["data-reflow-art"]}
        data-disabled-by={props.attrs["data-disabled-by"]}
        aria-disabled={props.attrs["aria-disabled"]}
        aria-description={props.attrs["aria-description"]}
        style={props.attrs.style}
        title={props.attrs.title}
        hidden={props.attrs.hidden}
        onPointerDown={props.attrs.onPointerDown}
        onClick={props.attrs.onClick}
        onDblClick={props.attrs.onDblClick}
        onContextMenu={props.attrs.onContextMenu}
        aria-label={props.name}
      >
        {props.draw()}
      </Trigger>
      <BarItems
        items={props.items}
        refusal={props.refusal}
        select={(item) => {
          selected = item;
        }}
        onEscape={inBar ? undefined : () => trigger?.focus({ preventScroll: true })}
      />
    </Root>
  );
};

/** A node the pack opens a menu on with a right-click (`ContextMenu<Name>`,
 *  XGlow's right-click `MenuTool`): the node itself is the trigger. */
export const PackContextMenu: Component<MenuProps> = (props) => (
  <ContextMenu>
    <ContextMenu.Trigger
      data-skin-node={props.attrs["data-skin-node"]}
      data-skin-role={props.attrs["data-skin-role"]}
      data-skin-action={props.attrs["data-skin-action"]}
      data-skin-popup-target={props.attrs["data-skin-popup-target"]}
      data-skin-on={props.attrs["data-skin-on"]}
      data-state={props.attrs["data-state"]}
      data-state-cause={props.attrs["data-state-cause"]}
      data-reflow-show={props.attrs["data-reflow-show"]}
      data-reflow-art={props.attrs["data-reflow-art"]}
      data-disabled-by={props.attrs["data-disabled-by"]}
      aria-disabled={props.attrs["aria-disabled"]}
      aria-description={props.attrs["aria-description"]}
      style={props.attrs.style}
      title={props.attrs.title}
      hidden={props.attrs.hidden}
      onPointerDown={props.attrs.onPointerDown}
      onClick={props.attrs.onClick}
      onDblClick={props.attrs.onDblClick}
      onContextMenu={props.attrs.onContextMenu}
      role={props.attrs.role}
      tabindex={props.attrs.tabindex}
      class={props.attrs.class}
      onKeyDown={props.attrs.onKeyDown}
      aria-label={props.attrs["aria-label"]}
    >
      {props.draw()}
    </ContextMenu.Trigger>
    <ContextMenu.Portal>
      {/* The menu's own name; the trigger keeps its primary action's. */}
      <ContextMenu.Content class="context-menu" aria-label={props.name}>
        <For each={props.items}>
          {(item) => (
            <>
              <Show when={item.apart}>
                <ContextMenu.Separator class="menu-dropdown-separator" />
              </Show>
              <ContextMenu.Item
                class={[
                  "context-menu-item",
                  item.danger && "menu-dropdown-item-danger",
                  props.refusal(item.run) !== undefined && "menu-dropdown-item-disabled",
                ]}
                disabled={props.refusal(item.run) !== undefined}
                aria-description={props.refusal(item.run)}
                title={props.refusal(item.run)}
                onSelect={() => props.run(item)}
              >
                {item.label}
              </ContextMenu.Item>
            </>
          )}
        </For>
      </ContextMenu.Content>
    </ContextMenu.Portal>
  </ContextMenu>
);
