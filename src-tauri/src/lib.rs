// Test and preview tools must never ship: a release build with either feature fails here.
#[cfg(all(not(debug_assertions), feature = "e2e-clock"))]
compile_error!("the e2e-clock feature is for debug test builds only");
#[cfg(all(not(debug_assertions), feature = "preview"))]
compile_error!("the preview feature is for debug preview builds only");

pub mod auth;
pub mod calendar;
pub mod commands;
pub mod db;
pub mod engine;
pub mod export;
pub mod history;
pub mod mini;
pub mod model;
pub mod notify;
pub mod session;
mod shell;
pub mod sync;
pub mod tray;
pub mod water;

pub use shell::run;
