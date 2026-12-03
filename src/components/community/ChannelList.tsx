import { type Component, createMemo, createSignal, For, type JSX, Show } from "solid-js";
import type { MenuNode } from "../../ipc/commands/dto_skin_menu";
import type { Category, Channel, Member } from "../../stores/community.store";
import { voiceState } from "../../stores/voice.store";
import { rovingList } from "../../utils/roving_list";
import type { GlyphName } from "../common/glyph_art";
import SkinGlyph from "../common/SkinGlyph";
import { callHandler, type Handler, RowMenu } from "../menu/RowMenu";
import CategoryHeader from "./CategoryHeader";

interface ChannelListProps {
  channels: Channel[];
  categories: Category[];
  members: Member[];
  /** Our own pseudonym in this community, as the Host serves it: the presence badge counts the others. */
  myPseudonymKey: string | null;
  selectedId?: string;
  communityId: string;
  /** Why we may not manage channels, in the Host's words, or null (never-hide). */
  manageDenied: string | null;
  onSelect: (id: string) => void;
  onVoiceJoin?: (id: string) => void;
  onRename?: (channelId: string, currentName: string) => void;
  onDelete?: (channelId: string) => void;
  onRenameCategory?: (categoryId: string, currentName: string) => void;
  onDeleteCategory?: (categoryId: string) => void;
  onCreateCategory?: () => void;
  onSetNotification?: (channelId: string, level: NotifyLevel) => void;
}

type NotifyLevel = "all" | "mentions" | "nothing";

/** The presence badge's meaning in words, so its number never reads as unread. */
function membersHere(n: number): string {
  return `${n} ${n === 1 ? "member" : "members"} here`;
}

const ChannelList: Component<ChannelListProps> = (props) => {
  const [collapsedCategories, setCollapsedCategories] = createSignal<Set<string>>(new Set());

  function toggleCategory(catId: string): void {
    setCollapsedCategories((prev) => {
      const next = new Set(prev);
      if (next.has(catId)) next.delete(catId);
      else next.add(catId);
      return next;
    });
  }

  const sortedCategories = createMemo(() =>
    [...props.categories].sort((a, b) => a.sortOrder - b.sortOrder)
  );

  // Roster grouping: count the other members focused on each channel. Drives
  // the "● N" presence indicator. Only members who share their location have
  // a non-null `location` (default-deny), so this naturally reflects
  // exactly what peers consented to expose. We are not counted: "1 here"
  // with only ourselves in the channel says nothing.
  const presenceByChannel = createMemo(() => {
    const counts: Record<string, number> = {};
    for (const m of props.members) {
      if (m.pseudonymKey === props.myPseudonymKey) continue;
      const loc = m.location;
      if (loc) counts[loc.channelId] = (counts[loc.channelId] ?? 0) + 1;
    }
    return counts;
  });

  // Architecture §10.8 — text-in-voice channels are only visible while the
  // viewer is connected to the parent voice channel.
  const visibleChannels = createMemo(() =>
    props.channels.filter(
      (ch) => !ch.parentVoiceChannelId || ch.parentVoiceChannelId === voiceState.channelId
    )
  );

  const categorizedChannels = createMemo(() => {
    const groups: { category: Category | null; channels: Channel[] }[] = [];
    const uncategorized = visibleChannels().filter((ch) => !ch.categoryId);
    if (uncategorized.length > 0) {
      groups.push({ category: null, channels: uncategorized });
    }
    for (const cat of sortedCategories()) {
      const catChannels = visibleChannels().filter((ch) => ch.categoryId === cat.id);
      groups.push({ category: cat, channels: catChannels });
    }
    return groups;
  });

  // A channel's icon by its kind (plan SK17-7a): a voice channel and a text
  // channel are the Community icons a pack may serve.
  function channelIcon(ch: Channel): GlyphName {
    if (ch.type === "voice") return "voice.server";
    if (ch.type === "stage") return "phone";
    if (ch.type === "announcement") return "megaphone";
    if (ch.type === "forum") return "thread";
    return "chat";
  }

  function channelIconClass(ch: Channel): string {
    if (ch.type === "announcement") return "channel-icon announcement-icon";
    return "channel-icon";
  }

  /** Never-hide: every item is listed; one we may not run is disabled with
   *  the Host's reason. Notifications are one choice, marked where the Host
   *  holds it. */
  function channelMenu(channel: Channel): MenuNode<Handler>[] {
    const manage = { refusal: props.manageDenied, target: channelTarget(channel) };
    const nodes: MenuNode<Handler>[] = [
      {
        kind: "action",
        id: "channel.rename",
        label: "Rename Channel",
        ...manage,
        run: () => props.onRename?.(channel.id, channel.name),
      },
      {
        kind: "action",
        id: "channel.delete",
        label: "Delete Channel",
        danger: true,
        ...manage,
        run: () => props.onDelete?.(channel.id),
      },
    ];
    const notify = props.onSetNotification;
    if (!notify) return nodes;
    const level = (value: NotifyLevel, label: string) => ({
      id: `channel.notify.${value}`,
      label,
      value,
      run: () => notify(channel.id, value),
    });
    return [
      ...nodes,
      { kind: "separator", id: "channel.sep.notify" },
      {
        kind: "submenu",
        id: "channel.notifications",
        label: "Notifications",
        target: channelTarget(channel),
        items: [
          {
            kind: "radioGroup",
            id: "channel.notify",
            label: "Notifications",
            selected: channel.notificationLevel ?? null,
            options: [
              level("all", "All Messages"),
              level("mentions", "Only Mentions"),
              level("nothing", "Nothing"),
            ],
          },
        ],
      },
    ];
  }

  /** The uncategorized header's menu: a new category, refused with the
   *  Host's reason when we may not manage channels. */
  function uncategorizedMenu(): MenuNode<Handler>[] {
    return [
      {
        kind: "action",
        id: "category.create",
        label: "Create Category…",
        refusal: props.onCreateCategory ? props.manageDenied : "Categories can't be made here.",
        run: () => props.onCreateCategory?.(),
      },
    ];
  }

  function categoryMenu(cat: Category): MenuNode<Handler>[] {
    const manage = { refusal: props.manageDenied };
    return [
      {
        kind: "action",
        id: "category.rename",
        label: "Rename Category",
        ...manage,
        run: () => props.onRenameCategory?.(cat.id, cat.name),
      },
      {
        kind: "action",
        id: "category.delete",
        label: "Delete Category",
        danger: true,
        ...manage,
        run: () => props.onDeleteCategory?.(cat.id),
      },
    ];
  }

  const channelTarget = (channel: Channel) => ({
    kind: "channel" as const,
    communityId: props.communityId,
    channelId: channel.id,
  });

  function renderChannel(channel: Channel): JSX.Element {
    return (
      <RowMenu
        attrs={{
          class: `channel-item ${props.selectedId === channel.id ? "channel-item-selected" : ""}`,
          onClick: () => props.onSelect(channel.id),
          onKeyDown: (e: KeyboardEvent) => {
            if (e.key === "Enter" && e.target === e.currentTarget) props.onSelect(channel.id);
          },
        }}
        nodes={channelMenu(channel)}
        run={callHandler}
      >
        <SkinGlyph name={channelIcon(channel)} class={channelIconClass(channel)} />
        <span class="channel-name">{channel.name}</span>
        <Show when={channel.locked}>
          <span
            class="channel-locked"
            role="img"
            title={channel.lockedReason}
            aria-label={channel.lockedReason ? `Locked: ${channel.lockedReason}` : "Locked"}
          >
            <SkinGlyph name="lock" class="channel-locked-icon" />
          </span>
        </Show>
        {(presenceByChannel()[channel.id] ?? 0) > 0 && (
          <span
            class="channel-presence-badge"
            role="img"
            title={membersHere(presenceByChannel()[channel.id])}
            aria-label={membersHere(presenceByChannel()[channel.id])}
          >
            <span class="channel-presence-dot" aria-hidden="true">
              ●
            </span>
            {presenceByChannel()[channel.id]}
          </span>
        )}
        {channel.unreadCount > 0 && <span class="channel-unread-badge">{channel.unreadCount}</span>}
        {channel.type === "voice" && (
          <button
            type="button"
            class="channel-voice-join-btn"
            title="Join Voice"
            aria-label={`Join voice channel ${channel.name}`}
            onClick={(e) => {
              e.stopPropagation();
              props.onVoiceJoin?.(channel.id);
            }}
          >
            <SkinGlyph name="phone" />
          </button>
        )}
      </RowMenu>
    );
  }

  return (
    <div class="channel-list" ref={rovingList(".channel-item")}>
      <For each={categorizedChannels()}>
        {(group) => {
          const isCollapsed = () =>
            group.category ? collapsedCategories().has(group.category.id) : false;

          return (
            <>
              <Show
                when={group.category}
                fallback={
                  <RowMenu nodes={uncategorizedMenu()} run={callHandler} label="Channels">
                    <div class="channel-section-header">Channels</div>
                  </RowMenu>
                }
              >
                {(cat) => (
                  // Never-hide: the category's menu is always there; its items are
                  // disabled with the Host's reason when we may not manage channels.
                  <RowMenu nodes={categoryMenu(cat())} run={callHandler}>
                    <CategoryHeader
                      name={cat().name}
                      isExpanded={!isCollapsed()}
                      onToggle={() => toggleCategory(cat().id)}
                    />
                  </RowMenu>
                )}
              </Show>
              <Show when={!isCollapsed()}>
                <For each={group.channels}>{(channel) => renderChannel(channel)}</For>
              </Show>
            </>
          );
        }}
      </For>

      {/* Never-hide: drawn always, disabled with the Host's reason. */}
      <Show when={props.onCreateCategory}>
        <button
          type="button"
          class="channel-create-category-btn"
          onClick={() => props.onCreateCategory?.()}
          disabled={props.manageDenied !== null}
          title={props.manageDenied ?? "Create Category"}
          aria-label="Create Category"
          aria-description={props.manageDenied ?? undefined}
        >
          <SkinGlyph name="plus-box" /> Category
        </button>
      </Show>
    </div>
  );
};

export default ChannelList;
