//! Compiles `rune/src/history` exactly as the root will, with its own tests, so the screen is
//! built and proved before the root wires it in. Delete this crate once `mod history;` lands in
//! the root crate (NAU-431).

#![forbid(unsafe_code)]

#[path = "../../mod.rs"]
pub mod history;
