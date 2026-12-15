//! Read-only upcoming meetings from Google Calendar (TRD §6.5, D17, P16, P19, P20).
//! A separate, optional Google grant per app profile. Tokens stay in Rust and the OS
//! credential store; the renderer only sees [`CalendarView`]. Nothing here writes to
//! Calendar, syncs, or touches focus counting.

pub mod commands;
pub mod config;
pub mod filter;
pub mod google;
pub mod service;
pub mod store;

pub use config::CalendarConfig;
pub use filter::Meeting;
pub use service::{CalendarService, CalendarView};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CalendarError {
    #[error("{0}")]
    Unconfigured(String),
    #[error("Couldn't reach Google: {0}")]
    Network(String),
    #[error("Sign in to Work Time to connect Google Calendar.")]
    SignedOut,
    #[error("Calendar connection cancelled.")]
    Cancelled,
    #[error("Calendar access was declined in the browser. Tasks and focus work as before.")]
    Denied,
    #[error("Google didn't grant calendar access, so nothing was connected. Tick the calendar permission to connect.")]
    NotGranted,
    #[error("Calendar access was removed in your Google Account, so Work Time stopped reading it. Connect again to see meetings.")]
    Revoked,
    #[error("The browser returned a response this connection didn't start, so it was ignored.")]
    StateMismatch,
    #[error("Google returned a token this app can't trust: {0}")]
    InvalidToken(String),
    #[error("Couldn't keep the calendar connection in the system keychain: {0}")]
    Storage(String),
}
