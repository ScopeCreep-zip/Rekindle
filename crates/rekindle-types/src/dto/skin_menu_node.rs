//! The Host's recursive menu model (menu audit §4, plan item 14): one
//! tagged tree per engine menu, with stable item ids, the target an item
//! acts on, the capability whose refusal disables it, and the live
//! selection a radio group or check shows. The shape is served on the
//! shell ([`super::skin_menu::MenuRegistry`]); the live values come with the
//! window's signals ([`MenuLive`] in
//! [`super::skin_signals::SkinSignalSet::menu`]) and [`bind`] puts the two
//! together, as the shell does: it decides nothing itself.
//!
//! The TypeScript mirror is `src/ipc/commands/dto_skin_menu.ts`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::skin_action::{Capability, SkinAction};

/// What an item acts on, as the Host resolved it. Selecting the item runs
/// its action, which the Host resolves on the window's own selection; the
/// target names that scope for the outcome oracle and the logs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum MenuTarget {
    /// The window itself (its frame, its session).
    Window,
    /// The window's friend: the buddy list's selected one, a chat's peer.
    Friend,
    /// The group conversation the window shows.
    Group,
    /// The community the window shows.
    Community,
    /// The window's selected game server.
    Server,
}

/// The live values a menu shows (ids are the constants in [`live`]).
pub mod live {
    /// The presence radio group (Status menu).
    pub const STATUS: &str = "status";
    /// The visual skin radio group (Tools → Skin).
    pub const SKIN: &str = "skin";
    /// The window's Always on Top check (each window's session menu).
    pub const ALWAYS_ON_TOP: &str = "alwaysOnTop";
}

/// Shared fields of every item but a separator (flattened into it, so no
/// `deny_unknown_fields`: serde refuses it under `flatten`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MenuNodeBase {
    /// Stable within the window's menu across re-serves
    /// (`file.logOff`, `actions.voice.mute`): the renderer keys rows by it
    /// and the real-app suite names outcomes by it.
    pub id: String,
    pub label: String,
    /// The Host's words for why the item cannot run now; present means
    /// unavailable (the item stays listed and shows them). Served `None`;
    /// [`bind`] fills it from the window's signals.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refusal: Option<String>,
    /// Destroys or ends something: drawn as such, and the Host routes it
    /// through its intent review.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub danger: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<MenuTarget>,
    /// The capability whose refusal disables the item (the same verdict
    /// a pack button running the action shows).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs: Option<Capability>,
}

/// One choice of a radio group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MenuRadioOption {
    #[serde(flatten)]
    pub base: MenuNodeBase,
    /// What the group's `selected` names when this option is chosen.
    pub value: String,
    pub run: SkinAction,
}

/// One menu item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum MenuNode {
    /// A plain command.
    Action {
        #[serde(flatten)]
        base: MenuNodeBase,
        run: SkinAction,
    },
    /// An independent on/off state (Always on Top, Mute Microphone).
    Checkbox {
        #[serde(flatten)]
        base: MenuNodeBase,
        checked: bool,
        /// Runs the toggle; the Host answers with the new `checked`.
        run: SkinAction,
    },
    /// Mutually exclusive choices (status, skin): `selected` is the chosen
    /// option's `value`, `None` for none.
    #[serde(rename_all = "camelCase")]
    RadioGroup {
        id: String,
        /// The group's accessible name ("Status", "Skin").
        label: String,
        selected: Option<String>,
        /// The served options; a group whose choices are the Host's live
        /// list (the skins) is served empty and [`bind`] fills it.
        options: Vec<MenuRadioOption>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refusal: Option<String>,
    },
    /// A cascade.
    Submenu {
        #[serde(flatten)]
        base: MenuNodeBase,
        items: Vec<MenuNode>,
    },
    Separator {
        id: String,
    },
}

impl MenuNode {
    /// The item's id.
    #[must_use]
    pub fn id(&self) -> &str {
        match self {
            Self::Action { base, .. } | Self::Checkbox { base, .. } | Self::Submenu { base, .. } => {
                &base.id
            }
            Self::RadioGroup { id, .. } | Self::Separator { id } => id,
        }
    }

    /// Every action this item (and its cascades and options) runs, depth
    /// first: what the clickables test resolves.
    pub fn runs(&self) -> Vec<(&str, &SkinAction)> {
        match self {
            Self::Action { base, run } | Self::Checkbox { base, run, .. } => {
                vec![(base.id.as_str(), run)]
            }
            Self::RadioGroup { options, .. } => options
                .iter()
                .map(|o| (o.base.id.as_str(), &o.run))
                .collect(),
            Self::Submenu { items, .. } => items.iter().flat_map(Self::runs).collect(),
            Self::Separator { .. } => Vec::new(),
        }
    }
}

/// A menu's live values for one window, computed by the Host with the
/// window's signals.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MenuLive {
    /// Each radio group's chosen value, by group id ([`live`]).
    pub selected: BTreeMap<String, String>,
    /// Each check's state, by item id ([`live`]).
    pub checked: BTreeMap<String, bool>,
    /// The options of each radio group the Host lists live (the skins),
    /// by group id.
    pub choices: BTreeMap<String, Vec<MenuRadioOption>>,
}

/// `nodes` with `live`'s values and the window's refusals (`refusal`
/// answers a capability's words while it is refused): what the shell
/// draws.
#[must_use]
pub fn bind(
    nodes: &[MenuNode],
    live: &MenuLive,
    refusal: &dyn Fn(Capability) -> Option<String>,
) -> Vec<MenuNode> {
    let refuse = |base: &MenuNodeBase| MenuNodeBase {
        refusal: base.needs.and_then(refusal),
        ..base.clone()
    };
    nodes
        .iter()
        .map(|node| match node {
            MenuNode::Action { base, run } => MenuNode::Action {
                base: refuse(base),
                run: run.clone(),
            },
            MenuNode::Checkbox { base, run, .. } => MenuNode::Checkbox {
                checked: live.checked.get(&base.id).copied().unwrap_or(false),
                base: refuse(base),
                run: run.clone(),
            },
            MenuNode::RadioGroup {
                id,
                label,
                options,
                refusal,
                ..
            } => MenuNode::RadioGroup {
                id: id.clone(),
                label: label.clone(),
                selected: live.selected.get(id).cloned(),
                options: if options.is_empty() {
                    live.choices.get(id).cloned().unwrap_or_default()
                } else {
                    options.clone()
                },
                refusal: refusal.clone(),
            },
            MenuNode::Submenu { base, items } => MenuNode::Submenu {
                base: refuse(base),
                items: bind(items, live, refusal),
            },
            MenuNode::Separator { id } => MenuNode::Separator { id: id.clone() },
        })
        .collect()
}
