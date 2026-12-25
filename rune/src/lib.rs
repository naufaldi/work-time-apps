//! Work Time, native desktop: the window's root composition, shared state and engine contract.
//! The `work-time` binary runs [`app::spec`]; surface screens and the desktop shell build on
//! [`wiring`] and [`engine`].

#![forbid(unsafe_code)]

pub mod account;
mod activity;
pub mod app;
pub mod calendar;
pub mod engine;
pub mod history;
pub mod launch;
pub mod limits;
pub mod notifications;
pub mod scene;
pub mod today;
pub mod updates;
pub mod water;
pub mod wiring;

#[cfg(test)]
mod harness;
#[cfg(test)]
mod perf;
#[cfg(test)]
mod tests;
