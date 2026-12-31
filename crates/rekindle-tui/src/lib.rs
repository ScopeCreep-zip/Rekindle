//! Rekindle's terminal client as a library. A host hands it input and the
//! Host's events and draws what it describes; the terminal program beside
//! this file is one such host.

#![forbid(unsafe_code)]
// Byte-index string slicing panics inside a multi-byte character.
#![deny(clippy::string_slice)]

pub mod a11y;
pub mod content;
pub mod motion;
pub mod scroll;
pub mod term;
pub mod text;
pub mod tokens;
