//! Shared type definitions for the Rekindle v2.0 community system.
//!
//! Tier 1 vocabulary crate — every other Rekindle crate depends on this.
//! Contains zero logic, zero I/O, zero async. Only data definitions.
//!
//! These are the v2.0 types for flat SMPL governance. They do NOT re-export
//! v1.0 types from rekindle-protocol — those are replaced, not wrapped.

#[cfg(all(feature = "webdriver-test", not(debug_assertions)))]
compile_error!("the webdriver-test feature is for debug builds only");

pub mod activity;
pub mod analytics;
pub mod attachment;
pub mod attention;
pub mod base64_bytes;
pub mod channel;
pub mod channel_keys;
pub mod config;
pub mod cross_device_sync;
pub mod dht_layout;
pub mod disappearing;
pub mod display;
pub mod display_catch_up;
pub mod domains;
pub mod draft;
pub mod dto;
pub mod duration;
pub mod epoch;
pub mod error;
pub mod event;
pub mod expression;
pub mod format_chars;
pub mod friend;
pub mod friend_code;
pub mod friend_store;
pub mod game_server;
pub mod governance;
pub mod group_dm;
pub mod history_place;
pub mod hybrid_time;
pub mod id;
pub mod image_kind;
pub mod intent;
pub mod invite;
pub mod join_refusal;
pub mod key_format;
pub mod link_preview;
pub mod member;
pub mod message;
pub mod notification;
pub mod own_post;
pub mod passphrase;
pub mod permissions;
pub mod preferences;
pub mod presence;
pub mod read_position;
pub mod search;
pub mod seq_set;
pub mod still_wanted;
pub mod subscription_events;
pub mod thread;
pub mod unlock;
pub mod video;

pub mod wire_json;
