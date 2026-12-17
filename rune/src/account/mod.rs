//! Accounts, sync and data controls: Clerk sign-in and registration in the system browser
//! (PKCE, loopback callback), tokens in the OS keychain, one profile per account, the sync
//! client for `sync-service/`, and the Account panel's sign-out, delete-copy, delete-account
//! and export controls.
//!
//! - [`auth`]: the Clerk OIDC public client and the token stores.
//! - [`session`]: the saved account, sign-in commit and sign-out on this computer.
//! - [`sync`]: the sync protocol, outbox and apply (`sync::store`).
//! - [`service`]: [`Accounts`], which runs every flow off the window's thread and reaches the
//!   engine only through [`EngineGate`].
//! - [`view`]: the Account chip and panel, generic over the root state through [`Host`].
//!
//! Ported from main's `src-tauri/src/{auth,session}.rs`, `src-tauri/src/sync/` and
//! `src/views/Account.tsx` (b0015af).

pub mod auth;
pub mod copy;
pub mod service;
pub mod session;
pub mod sync;
#[cfg(test)]
mod tests;
pub mod view;

pub use service::{
    AccountUpdate, AccountView, Accounts, Browser, Calendar, EngineGate, Outcome, Parts, Request,
    Revoke,
};
pub use view::{AccountUi, Host, receive, view};
