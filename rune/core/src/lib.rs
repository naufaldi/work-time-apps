//! Work Time's timer, to-do ledger and data engine. Everything here is plain Rust over one
//! SQLite file per profile: no desktop shell, no network and no operating-system calls, so
//! every surface (window, tray, mini window, command line, test) drives the same rules.
//!
//! - [`engine`]: the single owner of the timer phase, to-dos, effort, archive and categories.
//! - [`water`]: drink logging and the two kinds of water reminder.
//! - [`history`] and [`export`]: the read models over finished work.
//! - [`db`] and [`sync_schema`]: the migrations and the sync tables and triggers they install.
//! - [`profile`]: where each account's database lives and when it may be swapped or removed.
//! - [`notify`], [`mini`] and [`tray`]: alert words and delivery boundary, the mini window's
//!   one action, and the tray's text, each without the operating system.
//! - [`commands`]: the typed boundary every surface calls.
pub mod activity;
pub mod commands;
pub mod db;
pub mod engine;
pub mod export;
pub mod history;
pub mod mini;
pub mod model;
pub mod notify;
pub mod profile;
pub mod sync_schema;
pub mod tray;
pub mod water;
