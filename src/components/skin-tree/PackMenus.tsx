import { ContextMenu } from "@kobalte/core/context-menu";
import { Menubar } from "@kobalte/core/menubar";
import { type Component, createContext, For, type JSX, Show, useContext } from "solid-js";
import type { EngineMenu, MenuItem } from "../../ipc/commands/dto_skin_tree";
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

/** The served items of one engine menu (the Host's `MenuRegistry`), each
 *  run through the window's dispatcher. */
const BarItems: Component<{
  items: MenuItem[];
  run: (item: MenuItem) => void;
  onCloseAutoFocus: (e: Event) => void;
}> = (props) => (
  <Menubar.Portal>
    <Menubar.Content class="menu-dropdown" onCloseAutoFocus={props.onCloseAutoFocus}>
      <For each={props.items}>
        {(item) => (
          <>
            <Show when={item.apart}>
              <Menubar.Separator class="menu-dropdown-separator" />
            </Show>
            <Menubar.Item
              class={
                item.danger ? "menu-dropdown-item menu-dropdown-item-danger" : "menu-dropdown-item"
              }
              onSelect={() => props.run(item)}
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
  attrs: Record<string, unknown>;
  menu: EngineMenu;
  /**
   * The Host's accessible name for this menu (s54combat
   * `ShellNode.menuNames`); the words drawn, if any, are the node's own
   * label (NodeLabelView), served separately.
   */
  name: string | undefined;
  items: MenuItem[];
  run: (item: MenuItem) => void;
  children: JSX.Element;
}

const Menu: Component<MenuProps> = (props) => {
  // Closing the menu puts focus back on its title, its ring a keyboard user's only.
  const back = returnFocusToTrigger();
  return (
    <Menubar.Menu>
      <Menubar.Trigger
        ref={back.trigger}
        class="skin-menu"
        {...props.attrs}
        aria-label={props.name}
      >
        {props.children}
      </Menubar.Trigger>
      <BarItems items={props.items} run={props.run} onCloseAutoFocus={back.onCloseAutoFocus} />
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
          <For each={props.items}>
            {(item) => (
              <>
                <Show when={item.apart}>
                  <ContextMenu.Separator class="menu-dropdown-separator" />
                </Show>
                <ContextMenu.Item
                  class={
                    item.danger
                      ? "context-menu-item menu-dropdown-item-danger"
                      : "context-menu-item"
                  }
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
};
