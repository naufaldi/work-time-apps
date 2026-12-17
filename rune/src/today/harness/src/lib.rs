//! Compiles `rune/src/today` exactly as the root will, with its own tests, so the screen is
//! built and proved before the root wires it in. Delete this crate once `mod today;` lands in
//! `rune/src/main.rs` (NAU-431).

#![forbid(unsafe_code)]

#[path = "../../mod.rs"]
pub mod today;
