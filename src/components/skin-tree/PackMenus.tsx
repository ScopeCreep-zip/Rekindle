import { ContextMenu } from "@kobalte/core/context-menu";
import { Menubar, useMenubarContext } from "@kobalte/core/menubar";
import {
  batch,
  type Component,
  createContext,
  createUniqueId,
  For,
  type JSX,
  Show,
  useContext,
} from "solid-js";
import type { EngineMenu, MenuEntry, MenuItem } from "../../ipc/commands/dto_skin_tree";
import { returnFocusToTrigger } from "../../utils/dialog_focus";

/** Whether a menu sits inside the pack's menu bar (one Kobalte `Menubar`,
 *  so hover moves between open menus). */
export const InBar = createContext(false);

/** The pack's `MenuBar` node: the menus' container. */
export const PackMenuBar: Component<{ attrs: Record<string, unknown>; children: JSX.Element }> = (
  props
) => (
  <Menubar class="skin-menubar" {...props.attrs}>
    <InBar.Provider value={true}>{props.children}</InBar.Provider>
  </Menubar>
);

interface MenuEntriesProps {
  parts: Pick<
    typeof Menubar,
    "Item" | "Portal" | "Separator" | "Sub" | "SubContent" | "SubTrigger"
  >;
  panelClass: string;
  itemClass: string;
  items: MenuEntry[];
  run: (item: MenuItem) => void;
  refusal: (action: MenuItem["run"]) => string | undefined;
}

/** Render the Host's tree using the primitives of the menu that owns it. */
const MenuEntries: Component<MenuEntriesProps> = (props) => {
  const { Item, Portal, Separator, Sub, SubContent, SubTrigger } = props.parts;
  return (
    <For each={props.items}>
      {(entry) => (
        <>
          <Show when={entry.apart}>
            <Separator class="menu-dropdown-separator" />
          </Show>
          {"items" in entry ? (
            <Sub>
              <SubTrigger class={`${props.itemClass} menu-submenu-trigger`}>
                {entry.label}
              </SubTrigger>
              <Portal>
                <SubContent class={props.panelClass}>
                  <MenuEntries {...props} items={entry.items} />
                </SubContent>
              </Portal>
            </Sub>
          ) : (
            <Item
              classList={{
                [props.itemClass]: true,
                "menu-dropdown-item-danger": entry.danger,
                "menu-dropdown-item-disabled": props.refusal(entry.run) !== undefined,
              }}
              disabled={props.refusal(entry.run) !== undefined}
              aria-description={props.refusal(entry.run)}
              title={props.refusal(entry.run)}
              onSelect={() => props.run(entry)}
            >
              {entry.label}
            </Item>
          )}
        </>
      )}
    </For>
  );
};

interface MenuProps {
  attrs: Record<string, unknown>;
  menu: EngineMenu;
  /**
   * The Host's accessible name for this menu (s54combat
   * `ShellNode.menuNames`); the words drawn, if any, are the node's own
   * label (NodeLabelView), served separately.
   */
  name: string | undefined;
  items: MenuEntry[];
  run: (item: MenuItem) => void;
  /** The Host's reason an item's action is refused now (membership ended), if any. */
  refusal: (action: MenuItem["run"]) => string | undefined;
  children: JSX.Element;
}

const Menu: Component<MenuProps> = (props) => {
  // Closing the menu puts focus back on its title, its ring a keyboard user's only.
  const back = returnFocusToTrigger();
  const menubar = useMenubarContext();
  const value = createUniqueId();
  let trigger: HTMLElement | undefined;
  const onCloseAutoFocus = (event: Event) => {
    // Selecting an item closes its popup but leaves Kobalte's hover-to-open mode on.
    // A different current title means the user is still moving between open menus.
    if (
      menubar.value() === value &&
      menubar.autoFocusMenu() &&
      trigger?.getAttribute("aria-expanded") === "false"
    ) {
      if (document.activeElement === trigger) menubar.setAutoFocusMenu(false);
      else batch(menubar.closeMenu);
    }
    back.onCloseAutoFocus(event);
  };
  const leave: JSX.EventHandler<HTMLElement, FocusEvent> = (event) => {
    const bar = event.currentTarget.closest('[role="menubar"]');
    if (!bar || (event.relatedTarget instanceof Node && bar.contains(event.relatedTarget))) return;
    // An open menu's content is portaled. Let Kobalte handle its focus.
    if (bar.querySelector('[role="menuitem"][aria-expanded="true"]')) return;
    // Clear both signals together. Turning off auto-focus while a title is
    // still current reruns Kobalte's focus effect during this focus transfer.
    batch(menubar.closeMenu);
  };
  return (
    <Menubar.Menu value={value}>
      <Menubar.Trigger
        ref={(element) => {
          trigger = element;
          back.trigger(element);
        }}
        class="skin-menu"
        {...props.attrs}
        aria-label={props.name}
        on:focusout={leave}
      >
        {props.children}
      </Menubar.Trigger>
      <Menubar.Portal>
        <Menubar.Content class="menu-dropdown" onCloseAutoFocus={onCloseAutoFocus}>
          <MenuEntries
            parts={Menubar}
            panelClass="menu-dropdown"
            itemClass="menu-dropdown-item"
            items={props.items}
            run={props.run}
            refusal={props.refusal}
          />
        </Menubar.Content>
      </Menubar.Portal>
    </Menubar.Menu>
  );
};

/** A menu title the pack opens with a press (`Menu<Name>`); one laid
 *  outside a menu bar is its own one-menu bar. */
export const PackMenu: Component<MenuProps> = (props) => (
  <Show
    when={useContext(InBar)}
    fallback={
      <Menubar class="skin-menubar skin-menubar-lone">
        <Menu {...props} />
      </Menubar>
    }
  >
    <Menu {...props} />
  </Show>
);

/** A node the pack opens a menu on with a right-click (`ContextMenu<Name>`,
 *  XGlow's right-click `MenuTool`): the node itself is the trigger. */
export const PackContextMenu: Component<Omit<MenuProps, "menu">> = (props) => {
  const back = returnFocusToTrigger();
  return (
    <ContextMenu>
      <ContextMenu.Trigger ref={back.trigger} as="div" {...props.attrs}>
        {props.children}
      </ContextMenu.Trigger>
      <ContextMenu.Portal>
        {/* The menu's own name; the trigger keeps its primary action's. */}
        <ContextMenu.Content
          class="context-menu"
          aria-label={props.name}
          onCloseAutoFocus={back.onCloseAutoFocus}
        >
          <MenuEntries
            parts={ContextMenu}
            panelClass="context-menu"
            itemClass="context-menu-item"
            items={props.items}
            run={props.run}
            refusal={props.refusal}
          />
        </ContextMenu.Content>
      </ContextMenu.Portal>
    </ContextMenu>
  );
};
