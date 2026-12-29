import { ContextMenu } from "@kobalte/core/context-menu";
import { type Component, For, Show } from "solid-js";
import { markAllRead } from "../../actions/reading.actions";
import type { ConversationRef } from "../../ipc/channels/chat_events";
import { type Community, communityState } from "../../stores/community.store";
import { rovingList } from "../../utils/roving_list";
import SkinGlyph from "../common/SkinGlyph";

interface CommunityListProps {
  loading: boolean;
  selectedId?: string;
  onSelect: (id: string) => void;
  onSettings?: (id: string) => void;
}

const CommunityList: Component<CommunityListProps> = (props) => {
  const list = () => Object.values(communityState.communities);

  function unreads(c: Community): number {
    return c.channels.reduce((sum, ch) => sum + (ch.unreadCount ?? 0), 0);
  }

  function unreadChannels(c: Community): ConversationRef[] {
    return c.channels
      .filter((ch) => ch.unreadCount > 0)
      .map((ch) => ({ channel: { community: c.id, channel: ch.id } }));
  }

  return (
    // One row in the tab order, arrows between rows, Enter opens a row
    // (plan E7.3; the channel list's pattern).
    <div class="community-list" ref={rovingList(".community-item")}>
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
          <ContextMenu>
            <ContextMenu.Trigger
              as="div"
              title={community.name}
              class={`community-item ${props.selectedId === community.id ? "community-item-selected" : ""}`}
              onClick={() => props.onSelect(community.id)}
              onKeyDown={(e: KeyboardEvent) => {
                if (e.key === "Enter" && e.target === e.currentTarget) props.onSelect(community.id);
              }}
            >
              <div class="community-icon">{community.name.charAt(0).toUpperCase()}</div>
              <span class="community-name">{community.name}</span>
              <Show when={unreads(community) > 0}>
                <span class="community-unread-badge">{unreads(community)}</span>
              </Show>
            </ContextMenu.Trigger>
            <ContextMenu.Portal>
              <ContextMenu.Content class="context-menu">
                <ContextMenu.Item
                  class="context-menu-item"
                  disabled={unreads(community) === 0}
                  onSelect={() => void markAllRead(unreadChannels(community))}
                >
                  <SkinGlyph name="chat" class="context-menu-icon" />
                  Mark Read
                </ContextMenu.Item>
                <Show when={props.onSettings}>
                  <ContextMenu.Item
                    class="context-menu-item"
                    onSelect={() => props.onSettings!(community.id)}
                  >
                    <SkinGlyph name="settings" class="context-menu-icon" />
                    Settings
                  </ContextMenu.Item>
                </Show>
                <ContextMenu.Item
                  class="context-menu-item"
                  onSelect={() => navigator.clipboard.writeText(community.id)}
                >
                  <SkinGlyph name="copy" class="context-menu-icon" />
                  Copy ID
                </ContextMenu.Item>
              </ContextMenu.Content>
            </ContextMenu.Portal>
          </ContextMenu>
        )}
      </For>
    </div>
  );
};

export default CommunityList;
