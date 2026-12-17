//! Compiles `rune/src/calendar` exactly as the root will, with its own tests, so Calendar is
//! built and proved before the root wires it in. Delete this crate once `pub mod calendar;`
//! lands in `rune/src/lib.rs` (NAU-431).

#![forbid(unsafe_code)]

#[path = "../../mod.rs"]
pub mod calendar;
