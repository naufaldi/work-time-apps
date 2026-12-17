//! Compiles `rune/src/notifications` exactly as the root will, with its own tests, so
//! notifications are built and proved before the root wires them in. Delete this crate once
//! `pub mod notifications;` lands in `rune/src/lib.rs` (NAU-431).

#![forbid(unsafe_code)]

#[path = "../../mod.rs"]
pub mod notifications;
