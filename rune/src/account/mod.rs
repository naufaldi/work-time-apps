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
pub use view::{AccountUi, Host, close, receive, tick, view};

fn runtime_setting(key: &str) -> Option<String> {
    let packaged = option_env!("WORK_TIME_CLERK_ISSUER").is_some()
        || option_env!("WORK_TIME_CLERK_CLIENT_ID").is_some()
        || option_env!("WORK_TIME_CLERK_SIGN_UP_URL").is_some()
        || option_env!("WORK_TIME_SYNC_URL").is_some();
    if packaged && !cfg!(debug_assertions) {
        return None;
    }
    std::env::var_os(key).map(|value| value.into_string().unwrap_or_default())
}
