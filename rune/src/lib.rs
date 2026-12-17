//! Work Time, native desktop: the window's root composition, shared state and engine contract.
//! The `work-time` binary runs [`app::spec`]; surface screens and the desktop shell build on
//! [`wiring`] and [`engine`].

#![forbid(unsafe_code)]

pub mod app;
pub mod engine;
pub mod wiring;

#[cfg(test)]
mod harness;
#[cfg(test)]
mod tests;
