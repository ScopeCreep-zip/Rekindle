//! The data transfer objects Host calls answer with (plan E1.1): what every
//! frontend renders, in one camelCase shape, pinned by the DTO golden test.

pub mod audit;
pub mod channel_message;
pub mod command;
pub mod community;
pub mod community_capability;
pub mod community_co_creation;
pub mod community_profile;
pub mod dm;
pub mod friends;
pub mod group_dm;
pub mod group_lobby;
pub mod identity;
pub mod infoview;
pub mod local_search;
pub mod member_groups;
pub mod onboarding;
pub mod permission_catalogue;
pub mod presence;
pub mod servers;
pub mod skin;
pub mod skin_action;
pub mod skin_draft;
pub mod skin_layout;
pub mod skin_library;
pub mod skin_menu;
pub mod skin_menu_node;
mod skin_menu_roles;
pub mod skin_reflow;
pub mod skin_run;
pub mod skin_signals;
pub mod skin_title;
pub mod skin_tree;
pub mod skin_tree_label;
pub mod skin_tree_role;
pub mod skin_tree_span;
pub mod skin_tree_target;
pub mod transfer;
pub mod verdict;

pub use command::{CommandError, Done};
