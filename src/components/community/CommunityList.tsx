import { type Component, For, Show } from "solid-js";
import type { MenuNode } from "../../ipc/commands/dto_skin_menu";
import { type Community, communityState } from "../../stores/community.store";
import { callHandler, type Handler, RowMenu } from "../menu/RowMenu";

interface CommunityListProps {
  loading: boolean;
  selectedId?: string;
  onSelect: (id: string) => void;
  onSettings?: (id: string) => void;
  onLeave?: (id: string) => void;
}

const CommunityList: Component<CommunityListProps> = (props) => {
  const list = () => Object.values(communityState.communities);

  function unreads(c: Community): number {
    return c.channels.reduce((sum, ch) => sum + (ch.unreadCount ?? 0), 0);
  }

  /** The row's menu, acting on the row's own community. */
  function communityMenu(c: Community): MenuNode<Handler>[] {
    const target = { kind: "community" as const, id: c.id };
    const nodes: MenuNode<Handler>[] = [];
    const settings = props.onSettings;
    if (settings) {
      nodes.push({
        kind: "action",
        id: "community.settings",
        label: "Settings",
        target,
        run: () => settings(c.id),
      });
    }
    nodes.push({
      kind: "action",
      id: "community.copyId",
      label: "Copy ID",
      target,
      run: () => void navigator.clipboard.writeText(c.id),
    });
    const leave = props.onLeave;
    if (leave) {
      nodes.push(
        { kind: "separator", id: "community.sep.leave" },
        {
          kind: "action",
          id: "community.leave",
          label: "Leave",
          danger: true,
          target,
          run: () => leave(c.id),
        }
      );
    }
    return nodes;
  }

  return (
    <div class="community-list">
      <For
        each={list()}
        fallback={
          <div class="empty-placeholder">
            <div class="empty-placeholder-subtitle" role="status">
              {props.loading ? "Loading communities…" : "No communities"}
            </div>
          </div>
        }
      >
        {(community: Community) => (
          <RowMenu
            attrs={{
              class: `community-item ${props.selectedId === community.id ? "community-item-selected" : ""}`,
              onClick: () => props.onSelect(community.id),
            }}
            nodes={communityMenu(community)}
            run={callHandler}
          >
            <div class="community-icon">{community.name.charAt(0).toUpperCase()}</div>
            <span class="community-name">{community.name}</span>
            <Show when={unreads(community) > 0}>
              <span class="community-unread-badge">{unreads(community)}</span>
            </Show>
          </RowMenu>
        )}
      </For>
    </div>
  );
};

export default CommunityList;
