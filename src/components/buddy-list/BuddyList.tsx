import { type Component, createEffect, createMemo, createSignal, For, Show } from "solid-js";
import {
  handleBlockUser,
  handleCancelRequest,
  handleCreateFriendGroup,
  handleDoubleClickFriend,
  handleMoveFriendToGroup,
  handleRemoveFriend,
  handleResetSignalSession,
} from "../../actions/buddy.actions";
import { handleStartDmCall } from "../../actions/calls.actions";
import { handleLaunchGame } from "../../actions/game.actions";
import { handleRevokeRelay, handleVolunteerRelay, relayState } from "../../actions/relay.actions";
import { sendSkinSelection } from "../../actions/skin.actions";
import { commands } from "../../ipc/commands";
import type { MenuNode } from "../../ipc/commands/dto_skin_menu";
import { buddyListUI } from "../../stores/buddylist-ui.store";
import type { Friend } from "../../stores/friends.store";
import { friendsState } from "../../stores/friends.store";
import { addToast } from "../../stores/toast.store";
import { notJoinableText } from "../../utils/joinable_text";
import { rovingList } from "../../utils/roving_list";
import ScrollArea from "../common/ScrollArea";
import SimpleInputModal from "../common/SimpleInputModal";
import { callHandler, type Handler, RowMenu } from "../menu/RowMenu";
import BuddyGroup from "./BuddyGroup";

/** The list of our sent requests, shown as a group of its own. */
const AWAITING_RESPONSE = "Awaiting Response";

function matchesSearch(friend: Friend, query: string): boolean {
  const q = query.toLowerCase();
  if (friend.displayName.toLowerCase().includes(q)) return true;
  return friend.nickname?.toLowerCase().includes(q) ?? false;
}

/** Join the friend's game server through the Host's review; a refusal is shown. */
async function joinFriendGame(friend: Friend): Promise<void> {
  const game = friend.gameInfo;
  if (!game?.joinable || game.gameId === null || game.serverAddress === null) return;
  await handleLaunchGame(game.gameId, game.serverAddress, "friendPresence");
}

const BuddyList: Component = () => {
  const [selectedKey, setSelectedKey] = createSignal<string | null>(null);
  // A friend group's header selected instead (plan E7.15 IV5; null id = the default group).
  const [selectedGroup, setSelectedGroup] = createSignal<{ groupId: number | null } | null>(null);
  // A friend no longer listed (removed, blocked) is no longer selected.
  createEffect(() => {
    const key = selectedKey();
    if (key !== null && !(key in friendsState.friends)) setSelectedKey(null);
  });
  // The Host keeps this window's selection: the skin's selection-dependent
  // actions act on it and its capabilities come from it (plan SK2-A5).
  createEffect(() => {
    const key = selectedKey();
    const group = selectedGroup();
    void sendSkinSelection(
      key !== null
        ? { kind: "friend", arg: { publicKey: key } }
        : group !== null
          ? { kind: "friendGroup", arg: { groupId: group.groupId } }
          : null
    );
  });
  const [newGroupTarget, setNewGroupTarget] = createSignal<string | null>(null);

  const groupedFriends = createMemo(() => {
    const query = buddyListUI.searchQuery.trim();
    const groups: Record<string, Friend[]> = {};
    const pendingOut: Friend[] = [];
    for (const friend of Object.values(friendsState.friends)) {
      if (query && !matchesSearch(friend, query)) continue;
      if (friend.friendshipState === "pendingOut") {
        pendingOut.push(friend);
        continue;
      }
      const group = friend.group;
      if (!groups[group]) groups[group] = [];
      groups[group].push(friend);
    }
    const statusOrder = { online: 0, away: 1, busy: 2, offline: 3, invisible: 3 };
    for (const group of Object.values(groups)) {
      group.sort((a, b) => (statusOrder[a.status] ?? 3) - (statusOrder[b.status] ?? 3));
    }
    if (pendingOut.length > 0) {
      groups[AWAITING_RESPONSE] = pendingOut;
    }
    return groups;
  });

  // The groups by name, so each group and its rows keep their elements
  // while the friends change (presence, a signal push on selection):
  // iterating `Object.entries` made new tuples on every change, `For`
  // re-created every group and row, and a double-click straddling a change
  // landed on a replaced row (plan CR1 audit).
  const groupNames = createMemo(() => Object.keys(groupedFriends()));

  const hasFriends = createMemo(() => Object.keys(friendsState.friends).length > 0);
  const hasFilteredResults = createMemo(() => Object.keys(groupedFriends()).length > 0);

  /** The id of the group a label names: ours, or null for the Host's
   *  default group and the pending-request list. */
  function groupIdOf(name: string): number | null {
    if (name === AWAITING_RESPONSE) return null;
    return groupedFriends()[name]?.[0]?.groupId ?? null;
  }

  /** Our groups a friend can move to (not the pending-request list); the
   *  Host's default group moves them out of any group (id null). */
  const existingGroups = createMemo(() =>
    Object.keys(groupedFriends()).filter((name) => name !== AWAITING_RESPONSE)
  );

  function handleDblClick(publicKey: string): void {
    setSelectedGroup(null);
    setSelectedKey(publicKey);
    handleDoubleClickFriend(publicKey);
  }

  function handleSelectFriend(publicKey: string): void {
    setSelectedGroup(null);
    setSelectedKey(publicKey);
  }

  function handleSelectGroup(groupId: number | null): void {
    setSelectedKey(null);
    setSelectedGroup({ groupId });
  }

  async function moveToExistingGroup(friendKey: string, groupName: string): Promise<void> {
    await handleMoveFriendToGroup(friendKey, groupIdOf(groupName));
  }

  async function createGroupAndMove(friendKey: string, groupName: string): Promise<void> {
    const trimmed = groupName.trim();
    if (!trimmed) return;
    const groupId = await handleCreateFriendGroup(trimmed);
    if (groupId >= 0) {
      await handleMoveFriendToGroup(friendKey, groupId);
    }
  }

  let afterMenuClose: (() => void) | undefined;
  const finishMenu = (): void => {
    const run = afterMenuClose;
    afterMenuClose = undefined;
    if (run) queueMicrotask(run);
  };

  function buddyMenu(friend: Friend): MenuNode<Handler>[] {
    const key = friend.publicKey;
    const name = friend.displayName ?? key.slice(0, 12);
    const target = { kind: "friend" as const, key };
    const copyKey: MenuNode<Handler> = {
      kind: "action",
      id: "friend.copyKey",
      label: "Copy Public Key",
      target,
      run: () => void navigator.clipboard.writeText(key),
    };
    const block: MenuNode<Handler> = {
      kind: "action",
      id: "friend.block",
      label: "Block",
      danger: true,
      target,
      run: () => void handleBlockUser(key),
    };

    if (friend.friendshipState === "pendingOut") {
      return [
        {
          kind: "action",
          id: "friend.cancelRequest",
          label: "Cancel Request",
          danger: true,
          target,
          run: () => void handleCancelRequest(key),
        },
        block,
        { kind: "separator", id: "friend.sep.key" },
        copyKey,
      ];
    }

    return [
      {
        kind: "action",
        id: "friend.chat",
        label: "Chat",
        target,
        run: () => {
          afterMenuClose = () => void commands.openChatWindow(key);
        },
      },
      // Wave 12 W12.8: quick calls without opening the chat window first;
      // OutgoingCallPanel (CallController) shows "Calling…" globally.
      {
        kind: "action",
        id: "friend.voiceCall",
        label: "Voice Call",
        target,
        run: () => void handleStartDmCall(key, name, false),
      },
      {
        kind: "action",
        id: "friend.videoCall",
        label: "Video Call",
        target,
        run: () => void handleStartDmCall(key, name, true),
      },
      {
        kind: "action",
        id: "friend.profile",
        label: "View Profile",
        target,
        run: () => {
          afterMenuClose = () => void commands.openProfileWindow(key);
        },
      },
      // Always shown (owner: no button is hidden); enabled only while the
      // Host states the friend's game is joinable (IV3c), and otherwise says
      // why. A refused launch is shown, never dropped.
      {
        kind: "action",
        id: "friend.joinGame",
        label: "Join Game",
        refusal: friend.gameInfo?.joinable === true ? null : notJoinableText(friend.gameInfo),
        target,
        run: () => void joinFriendGame(friend),
      },
      { kind: "separator", id: "friend.sep.group" },
      {
        kind: "submenu",
        id: "friend.moveToGroup",
        label: "Move to Group",
        target,
        items: [
          ...existingGroups().map(
            (group): MenuNode<Handler> => ({
              kind: "action",
              id: `friend.moveToGroup.${group}`,
              label: group,
              target,
              run: () => void moveToExistingGroup(key, group),
            })
          ),
          { kind: "separator", id: "friend.moveToGroup.sep" },
          {
            kind: "action",
            id: "friend.moveToGroup.new",
            label: "+ New Group…",
            target,
            run: () => setNewGroupTarget(key),
          },
        ],
      },
      { kind: "separator", id: "friend.sep.session" },
      {
        kind: "action",
        id: "friend.relay",
        label: relayState.volunteeredFor[key]
          ? "Stop relaying for this friend"
          : "Volunteer to relay for this friend",
        target,
        run: () =>
          void (relayState.volunteeredFor[key]
            ? handleRevokeRelay(key)
            : handleVolunteerRelay(key)),
      },
      copyKey,
      // B6: an explicit Signal session reset. The Host confirms it, since the
      // safety stance forbids an automatic re-handshake: the user verifies
      // the peer's safety number out of band before sensitive talk resumes.
      {
        kind: "action",
        id: "friend.resetSession",
        label: "Reset Secure Session",
        target,
        run: () =>
          void handleResetSignalSession(key).then((err) => {
            if (err) addToast(err, "error");
          }),
      },
      { kind: "separator", id: "friend.sep.remove" },
      {
        kind: "action",
        id: "friend.remove",
        label: "Remove Friend",
        danger: true,
        target,
        run: () => void handleRemoveFriend(key),
      },
      block,
    ];
  }

  return (
    <ScrollArea class="buddy-list" ref={rovingList(".buddy-group-header, .buddy-item")}>
      <Show
        when={hasFriends()}
        fallback={
          <div class="empty-placeholder">
            <div class="empty-placeholder-title">No Friends Yet</div>
            <div class="empty-placeholder-subtitle">Add a friend to get started</div>
          </div>
        }
      >
        <Show
          when={hasFilteredResults()}
          fallback={
            <div class="empty-placeholder">
              <div class="empty-placeholder-subtitle">No matches</div>
            </div>
          }
        >
          <div class="buddy-tree" role="tree" aria-label="Friends">
            <For each={groupNames()}>
              {(name) => (
                <BuddyGroup
                  name={name}
                  groupId={groupIdOf(name)}
                  friends={groupedFriends()[name] ?? []}
                  selectedKey={selectedKey()}
                  groupSelected={
                    name !== AWAITING_RESPONSE &&
                    selectedGroup()?.groupId === groupIdOf(name) &&
                    selectedGroup() !== null
                  }
                  onSelectGroup={
                    name === AWAITING_RESPONSE
                      ? undefined
                      : () => handleSelectGroup(groupIdOf(name))
                  }
                  onDoubleClick={handleDblClick}
                  onSelect={handleSelectFriend}
                  renderItem={(friend, item) => (
                    <RowMenu nodes={buddyMenu(friend)} run={callHandler} onClose={finishMenu}>
                      {item}
                    </RowMenu>
                  )}
                />
              )}
            </For>
          </div>
        </Show>
      </Show>
      <SimpleInputModal
        isOpen={newGroupTarget() !== null}
        title="New group"
        placeholder="Group name"
        submitLabel="Create"
        onClose={() => setNewGroupTarget(null)}
        onSubmit={async (value) => {
          const target = newGroupTarget();
          if (target) {
            await createGroupAndMove(target, value);
          }
        }}
      />
    </ScrollArea>
  );
};

export default BuddyList;
