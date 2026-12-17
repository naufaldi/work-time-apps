//! Compiles `rune/src/account` exactly as the root will, with its own tests, so accounts, sync
//! and the data controls are built and proved before the root wires them in. Delete this crate
//! once `mod account;` lands in the root crate (NAU-431).

#![forbid(unsafe_code)]

#[path = "../../mod.rs"]
pub mod account;
