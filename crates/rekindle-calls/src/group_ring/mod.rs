//! Policy and state for verified group rings.

mod glare;
pub mod quota;
mod scope;

pub use glare::{compete, Glare};
pub use scope::{
    canonical_roster, check_offer, check_selection, current_binding, OfferCheck, RingStart,
};
