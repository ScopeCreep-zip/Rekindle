//! The pack's component tree (plan SK2, design `sk2/design.md` §5): the
//! name → role table, the importer that resolves a pack's tiles into a
//! [`rekindle_types::dto::skin_tree::SkinTree`], the Host's validation
//! (rules 1–10, run by [`crate::shape::check`] before a package is served)
//! and the stylesheet's one rule per node. The shell renders it in SK2-S2.

pub mod ad;
mod anchor;
mod anchor_client;
mod anchor_share;
pub mod brand;
pub(crate) mod brand_baked;
pub(crate) mod call_controls;
pub mod chat_roles;
pub mod chat_slots;
mod clip;
pub mod community_row;
pub mod compose;
pub mod content;
pub mod cover;
pub mod css;
pub mod dim;
pub(crate) mod direct_chat_toolbar;
pub mod disabled;
mod fit;
pub mod glyph_face;
mod glyph_ink;
pub(crate) mod grip_names;
pub mod import;
mod import_sizing;
pub mod inset;
mod keep;
pub mod label_style;
mod layer;
pub mod menu_art;
pub(crate) mod menu_names;
mod outdent;
pub mod owners;
mod passes;
pub mod pieces;
pub mod place;
pub(crate) mod place_hold;
mod place_order;
pub mod popup;
pub(crate) mod popup_content;
pub(crate) mod reflow;
pub mod reflow_rows;
pub mod roles;
pub mod row_pages;
mod settle;
mod sibs;
pub(crate) use sibs::Sibs;
mod span_css;
pub(crate) mod state_art;
mod status_field;
mod tab_step;
pub mod target;
pub mod text_box;
pub mod text_top;
pub mod titles;
pub(crate) mod triggers;
pub mod validate;
pub(crate) mod view_title;
pub mod wired;
pub mod words_span;

#[cfg(test)]
mod anchor_moving_tests;
#[cfg(test)]
mod anchor_tests;
#[cfg(test)]
mod chat_import_tests;
#[cfg(test)]
mod chat_tests;
#[cfg(test)]
mod communities_tab_tests;
#[cfg(test)]
mod community_row_tests;
#[cfg(test)]
mod community_tests;
#[cfg(test)]
mod compose_tests;
#[cfg(test)]
mod content_tests;
#[cfg(test)]
mod disabled_tests;
#[cfg(test)]
mod fit_tests;
#[cfg(test)]
mod former_tests;
#[cfg(test)]
mod golden_tests;
#[cfg(test)]
mod grip_menu_tests;
#[cfg(test)]
mod grip_tests;
#[cfg(test)]
mod hit_stack_tests;
#[cfg(test)]
mod inset_tests;
#[cfg(test)]
mod label_style_tests;
#[cfg(test)]
mod overlap_tests;
#[cfg(test)]
mod place_tests;
#[cfg(test)]
mod placement_tests;
#[cfg(test)]
mod popup_content_tests;
#[cfg(test)]
mod rail_tests;
#[cfg(test)]
mod role_rules_tests;
#[cfg(test)]
mod row_pages_tests;
#[cfg(test)]
mod settle_tests;
#[cfg(test)]
mod stack_tests;
#[cfg(test)]
mod target_tests;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod text_box_tests;
#[cfg(test)]
mod text_top_tests;
#[cfg(test)]
mod triggers_tests;
#[cfg(test)]
mod wired_tests;

#[cfg(test)]
mod title_targets_tests;
