// The windows the real-app specs size and check (plan E7.12): each
// window's served minimum, default and maximum, and the containers its
// geometry checks read. The sizing and layout helpers are `windows.ts`.

export interface Size {
  width: number;
  height: number;
}

export interface WindowCase {
  name: string;
  min: Size;
  def: Size;
  max?: Size;
  /** Containers whose declared gaps must sit on the spacing grid. */
  spacing: string[];
  /** Under a skin's tree, which draws none of the app's bars: the containers
   *  the app itself draws inside the tree, in place of `spacing`. */
  treeSpacing?: string[];
  /** More such containers, rendered only when the window has data. */
  spacingWithData?: string[];
  /** Content panes, rendered when the window has data, that must never scroll sideways. */
  panes?: string[];
  /** Elements this window overlaps on purpose, exempt from the overlap check only (`GeometryOptions.overlapAllow`). */
  overlapAllow?: string[];
}

const SETTINGS_SIZES = { def: { width: 500, height: 550 }, min: { width: 420, height: 450 } };

export const LOGIN: WindowCase = {
  name: "login",
  def: { width: 380, height: 480 },
  min: { width: 340, height: 440 },
  spacing: [".xfire-titlebar"],
};

export const BUDDY_LIST: WindowCase = {
  name: "buddy-list",
  def: { width: 320, height: 650 },
  min: { width: 300, height: 500 },
  max: { width: 400, height: 900 },
  spacing: [".xfire-titlebar", ".status-bar", ".menu-bar"],
  treeSpacing: [".skin-tree-view-content"],
  spacingWithData: [".buddy-group-header"],
  panes: [".buddy-list"],
  // The bell's count badge sits on the glyph's corner by design (lead
  // decision O1, 2026-11-19); its row, clipping and text are still checked.
  overlapAllow: [".notification-badge"],
};

/** The buddy list on its Communities tab: no friend groups, so no group headers. */
export const BUDDY_LIST_COMMUNITIES: WindowCase = {
  ...BUDDY_LIST,
  name: "buddy-list-communities",
  spacingWithData: [],
};

/**
 * Settings → Profile (plan E7.2 game time). Settings opens on this tab
 * (SettingsWindow.tsx `getInitialTab`), so it is also E7.12's "settings"
 * case.
 */
export const SETTINGS_PROFILE: WindowCase = {
  name: "settings-profile",
  ...SETTINGS_SIZES,
  spacing: [".xfire-titlebar", ".form-tabs"],
  panes: [".settings-content"],
};

/** Settings → Privacy (plan E7.1): the quick wipe's fields and buttons beside the switches. */
export const SETTINGS_PRIVACY: WindowCase = {
  name: "settings-privacy",
  ...SETTINGS_SIZES,
  spacing: [".xfire-titlebar", ".form-tabs", ".form-field-row"],
  panes: [".settings-content"],
};

/** Settings → Appearance (plan E7.7.2): the skin list. */
export const SETTINGS_APPEARANCE: WindowCase = {
  name: "settings-appearance",
  ...SETTINGS_SIZES,
  spacing: [".xfire-titlebar", ".form-tabs"],
  spacingWithData: [".skin-list"],
};

export const CHAT_DM: WindowCase = {
  name: "chat-dm",
  def: { width: 480, height: 550 },
  min: { width: 380, height: 400 },
  spacing: [".xfire-titlebar", ".message-input-wrapper", ".message-input-shell"],
  panes: [".chat-message-area"],
};

export const CHAT_GROUP: WindowCase = {
  name: "chat-group",
  def: { width: 480, height: 550 },
  min: { width: 380, height: 400 },
  spacing: [
    ".xfire-titlebar",
    ".group-chat-header",
    ".group-chat-members",
    ".message-input-wrapper",
  ],
  panes: [".chat-message-area"],
};

export const CALL: WindowCase = {
  name: "call",
  def: { width: 420, height: 540 },
  min: { width: 360, height: 420 },
  spacing: [".xfire-titlebar", ".active-call-controls"],
};

export const PROFILE: WindowCase = {
  name: "profile",
  def: { width: 380, height: 500 },
  min: { width: 340, height: 420 },
  spacing: [".xfire-titlebar"],
};

export const COMMUNITY: WindowCase = {
  name: "community",
  def: { width: 900, height: 650 },
  min: { width: 750, height: 500 },
  spacing: [".xfire-titlebar", ".community-sidebar-header"],
  treeSpacing: [".community-sidebar-header"],
  spacingWithData: [
    ".channel-list",
    ".member-list",
    ".member-list-header",
    ".community-channel-header",
  ],
  panes: [".chat-message-area", ".channel-list", ".member-list"],
};

/** Settings → Appearance with a built-in's credits panel open (plan E7.7.3d). */
export const SETTINGS_APPEARANCE_CREDITS: WindowCase = {
  ...SETTINGS_APPEARANCE,
  name: "settings-appearance-credits",
};

/**
 * The skin editor's own window (plan E7.7.5; `windows::open_skin_editor`'s
 * sizes), opened from Settings → Appearance → "Edit a skin…".
 */
export const SKIN_EDITOR: WindowCase = {
  name: "skin-editor",
  def: { width: 640, height: 620 },
  min: { width: 480, height: 480 },
  spacing: [".xfire-titlebar", ".skin-editor-bar"],
  spacingWithData: [".skin-editor-meta", ".skin-region-import", ".skin-pairs"],
};
