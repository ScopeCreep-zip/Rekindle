// Run with node --experimental-transform-types --test scripts/tests/row-menus.mjs.
// Plan item 14 (c): a context menu on every row target. The trees are plain
// data built from each row's handlers (`components/buddy-list/row_menus.ts`,
// `components/community/row_menus.ts`, `components/chat/message_menu.ts`),
// so these check what each lists, in what order, what it runs, and that a
// refused item stays listed with its words; then that each of the six rows
// opens its tree through `RowMenu` (a buddy-group header used to start an
// inline rename on a right press).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const root = new URL("../../", import.meta.url);
const load = (path) => import(new URL(path, root).href);
// Loaded per test, so each test answers for itself where a module is missing.
const buddyMenus = () => load("src/components/buddy-list/row_menus.ts");
const communityMenus = () => load("src/components/community/row_menus.ts");
const messageMenus = () => load("src/components/chat/message_menu.ts");

const ids = (nodes) => nodes.map((n) => n.id);
const item = (nodes, id) => nodes.find((n) => n.id === id);
/** Handlers that record which one ran. */
function spy() {
  const ran = [];
  const fn =
    (name) =>
    (...args) =>
      ran.push([name, ...args]);
  return { ran, fn };
}

test("a buddy-group header folds and renames; the label follows the fold", async () => {
  const buddy = await buddyMenus();
  const { ran, fn } = spy();
  const open = buddy.buddyGroupMenu({
    groupId: 7,
    name: "Clan",
    collapsed: false,
    onToggle: fn("toggle"),
    onRename: fn("rename"),
  });
  assert.deepEqual(ids(open), ["group.fold", "group.rename"]);
  assert.equal(item(open, "group.fold").label, "Collapse Group");
  assert.equal(item(open, "group.rename").refusal, null);
  assert.deepEqual(item(open, "group.fold").target, { kind: "group", id: "7" });
  for (const n of open) n.run();
  assert.deepEqual(ran, [["toggle"], ["rename"]]);
  const folded = buddy.buddyGroupMenu({
    groupId: 7,
    name: "Clan",
    collapsed: true,
    onToggle: fn("toggle"),
    onRename: fn("rename"),
  });
  assert.equal(item(folded, "group.fold").label, "Expand Group");
});

test("the default list keeps Rename listed, refused in words", async () => {
  const buddy = await buddyMenus();
  const nodes = buddy.buddyGroupMenu({
    groupId: null,
    name: "Friends",
    collapsed: false,
    onToggle: () => {},
    onRename: () => {},
  });
  assert.deepEqual(ids(nodes), ["group.fold", "group.rename"], "never hidden");
  assert.match(item(nodes, "group.rename").refusal, /only your groups can be renamed/);
  assert.deepEqual(item(nodes, "group.rename").target, { kind: "group", id: "Friends" });
});

test("a group chat row opens its chat or leaves, the leave marked destructive", async () => {
  const buddy = await buddyMenus();
  const { ran, fn } = spy();
  const nodes = buddy.groupChatMenu("g1", fn("open"), fn("leave"));
  assert.deepEqual(ids(nodes), ["groupChat.open", "groupChat.sep.leave", "groupChat.leave"]);
  assert.equal(item(nodes, "groupChat.open").label, "Open Chat");
  assert.equal(item(nodes, "groupChat.leave").label, "Leave Group");
  assert.equal(item(nodes, "groupChat.leave").danger, true);
  assert.equal(item(nodes, "groupChat.sep.leave").kind, "separator");
  assert.deepEqual(item(nodes, "groupChat.leave").target, { kind: "group", id: "g1" });
  item(nodes, "groupChat.open").run();
  item(nodes, "groupChat.leave").run();
  assert.deepEqual(ran, [["open"], ["leave"]]);
});

test("a community row opens its window or leaves, the leave marked destructive", async () => {
  const buddy = await buddyMenus();
  const { ran, fn } = spy();
  const nodes = buddy.communityRowMenu("c1", fn("open"), fn("leave"));
  assert.deepEqual(ids(nodes), ["community.open", "community.sep.leave", "community.leave"]);
  assert.equal(item(nodes, "community.open").label, "Open Community");
  assert.equal(item(nodes, "community.leave").label, "Leave Community");
  assert.equal(item(nodes, "community.leave").danger, true);
  assert.deepEqual(item(nodes, "community.open").target, { kind: "community", id: "c1" });
  item(nodes, "community.open").run();
  item(nodes, "community.leave").run();
  assert.deepEqual(ran, [["open"], ["leave"]]);
});

test("our own member row edits our profile, then the roles cascade as served", async () => {
  const community = await communityMenus();
  const { ran, fn } = spy();
  const target = { kind: "member", communityId: "c1", pseudonymKey: "pk" };
  const roles = {
    kind: "submenu",
    id: "member.roles",
    label: "Manage Roles",
    refusal: "Your role cannot manage roles.",
    items: [],
  };
  const nodes = community.selfMemberMenu(target, fn("edit"), roles);
  assert.deepEqual(ids(nodes), ["member.editProfile", "member.sep.roles", "member.roles"]);
  assert.equal(nodes[2], roles, "the Host's verdict, carried as it came");
  assert.equal(item(nodes, "member.roles").refusal, "Your role cannot manage roles.");
  assert.deepEqual(item(nodes, "member.editProfile").target, target);
  item(nodes, "member.editProfile").run();
  assert.deepEqual(ran, [["edit"]]);
  assert.deepEqual(ids(community.selfMemberMenu(target, fn("edit"), undefined)), [
    "member.editProfile",
  ]);
});

test("the Channels header makes a category, refused with the Host's words", async () => {
  const community = await communityMenus();
  const { ran, fn } = spy();
  const allowed = community.uncategorizedMenu(fn("create"), null);
  assert.deepEqual(ids(allowed), ["category.create"]);
  assert.equal(allowed[0].refusal, null);
  allowed[0].run();
  assert.deepEqual(ran, [["create"]]);
  const denied = community.uncategorizedMenu(fn("create"), "You lack Manage Channels.");
  assert.equal(denied[0].refusal, "You lack Manage Channels.", "the Host's reason");
  const none = community.uncategorizedMenu(undefined, null);
  assert.match(none[0].refusal, /\w+ \w+/, "listed, refused in words");
  none[0].run();
});

const message = (over = {}) => ({
  serverMessageId: "msg_1",
  body: "gg",
  isOwn: false,
  pinned: false,
  ...over,
});
const allHandlers = (fn, m) => ({
  message: m,
  onReply: fn("reply"),
  onPin: fn("pin"),
  onCreateThread: fn("thread"),
  onForward: fn("forward"),
  onEdit: fn("edit"),
  onDelete: fn("delete"),
  onAdminDelete: fn("remove"),
});

test("a message lists Copy Text and only the toolbar actions its window passed", async () => {
  const { messageMenu } = await messageMenus();
  assert.deepEqual(ids(messageMenu({ message: message() })), ["message.copy"]);
  const { fn } = spy();
  assert.deepEqual(ids(messageMenu({ message: message(), onReply: fn("reply") })), [
    "message.reply",
    "message.copy",
  ]);
});

test("someone else's message: the toolbar's order, then the destructive pair", async () => {
  const { messageMenu } = await messageMenus();
  const { ran, fn } = spy();
  const m = message();
  const nodes = messageMenu(allHandlers(fn, m));
  assert.deepEqual(ids(nodes), [
    "message.reply",
    "message.copy",
    "message.pin",
    "message.thread",
    "message.forward",
    "message.sep.delete",
    "message.delete",
    "message.remove",
  ]);
  assert.equal(item(nodes, "message.delete").danger, true);
  assert.equal(item(nodes, "message.remove").danger, true);
  for (const n of nodes) if (n.kind === "action" && n.id !== "message.copy") n.run();
  assert.deepEqual(ran, [
    ["reply", m],
    ["pin", "msg_1"],
    ["thread", "msg_1"],
    ["forward", "msg_1"],
    ["delete", "msg_1"],
    ["remove", "msg_1"],
  ]);
});

test("our own message edits, never removes as a moderator", async () => {
  const { messageMenu } = await messageMenus();
  const { ran, fn } = spy();
  const nodes = messageMenu(allHandlers(fn, message({ isOwn: true, pinned: true })));
  assert.ok(ids(nodes).includes("message.edit"));
  assert.ok(!ids(nodes).includes("message.remove"));
  assert.equal(item(nodes, "message.pin").label, "Unpin Message");
  item(nodes, "message.edit").run();
  assert.deepEqual(ran, [["edit", "msg_1", "gg"]]);
});

test("the moderator's remove stays listed with the Host's refusal words", async () => {
  const { messageMenu } = await messageMenus();
  const { fn } = spy();
  const nodes = messageMenu({
    ...allHandlers(fn, message()),
    adminDeleteDenied: "Their role outranks yours.",
  });
  assert.equal(item(nodes, "message.remove").refusal, "Their role outranks yours.");
  assert.equal(item(nodes, "message.delete").refusal, undefined);
});

test("a message not yet sent offers only Reply and Copy Text", async () => {
  const { messageMenu } = await messageMenus();
  const { fn } = spy();
  const nodes = messageMenu(allHandlers(fn, message({ serverMessageId: null })));
  assert.deepEqual(ids(nodes), ["message.reply", "message.copy"]);
});

test("Copy Text copies the message's words", async () => {
  const { messageMenu } = await messageMenus();
  const copied = [];
  const was = Object.getOwnPropertyDescriptor(globalThis, "navigator");
  Object.defineProperty(globalThis, "navigator", {
    configurable: true,
    value: { clipboard: { writeText: (t) => copied.push(t) } },
  });
  try {
    item(messageMenu({ message: message({ body: "see you at 9" }) }), "message.copy").run();
  } finally {
    if (was) Object.defineProperty(globalThis, "navigator", was);
  }
  assert.deepEqual(copied, ["see you at 9"]);
});

const src = (path) => readFileSync(new URL(path, root), "utf8");

test("each of the six row targets opens its tree through RowMenu", () => {
  const buddyGroup = src("src/components/buddy-list/BuddyGroup.tsx");
  assert.doesNotMatch(buddyGroup, /onContextMenu=/, "a right press no longer starts a rename");
  assert.match(buddyGroup, /buddyGroupMenu\(/);
  assert.match(buddyGroup, /<RowMenu nodes=\{groupMenu\(\)\}/);
  const groupDms = src("src/components/buddy-list/GroupDmList.tsx");
  assert.match(groupDms, /groupChatMenu\(/);
  assert.match(groupDms, /<RowMenu nodes=\{groupMenu\(group\.groupId\)\}/);
  const communities = src("src/components/buddy-list/CommunityListCompact.tsx");
  assert.match(communities, /communityRowMenu\(/);
  assert.match(communities, /<RowMenu\s+nodes=\{communityMenu\(community\)\}/);
  const bubble = src("src/components/chat/MessageBubble.tsx");
  assert.match(bubble, /<RowMenu\s+as="article"[\s\S]*?nodes=\{messageMenu\(props\)\}/);
  const members = src("src/components/community/MemberList.tsx");
  assert.match(members, /selfMemberMenu\(/);
  assert.match(members, /nodes=\{isSelf\(\) \? selfMenu\(member\) : memberMenu\(member\)\}/);
  const channels = src("src/windows/community_window/CommunitySidebar.tsx");
  assert.match(
    channels,
    /nodes=\{uncategorizedMenu\(\s*\(\) => vm\.setShowCreateCategory\(true\),\s*vm\.denied\("manageChannels"\)\s*\)\}/
  );
});

test("a row menu's trigger can be the message's own article", () => {
  const rowMenu = src("src/components/menu/RowMenu.tsx");
  assert.match(rowMenu, /as\?: "div" \| "article"/);
  assert.match(rowMenu, /<ContextMenu\.Trigger as=\{props\.as \?\? "div"\}/);
});
