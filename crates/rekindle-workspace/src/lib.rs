//! Sessions, tabs and pane layouts, as the Host and every frontend share
//! them.
//!
//! Pure data and total operations: no I/O, no async, no clock. An operation
//! returns the changed value or a typed refusal, and a refusal changes
//! nothing.
//!
//! - [`target`]: what a pane shows, and which conversation that is.
//! - [`session`]: what is open, in which order, and every change to it.
//! - [`arrangement`]: where the terminals place it, one [`layout`] per tab.
//! - [`workspace`]: the two together, and every change a terminal asks for.
//! - [`draft`]: the composer machine.

#![forbid(unsafe_code)]

pub mod arrangement;
pub mod draft;
#[cfg(test)]
mod fixture;
pub mod layout;
pub mod session;
pub mod step;
pub mod target;
pub mod workspace;
