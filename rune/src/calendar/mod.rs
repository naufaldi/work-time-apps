//! Calendar: read-only upcoming meetings from Google Calendar (TRD \u{a7}6.5, D17, P16, P19,
//! P20), ported from main's `src-tauri/src/calendar` and `src/views/Calendar.tsx` (b0015af).
//!
//! A separate, optional Google grant per app profile with one read-only scope. Tokens stay in
//! Rust and the OS credential store; the window only ever holds a [`CalendarView`]. Nothing
//! here writes to Calendar, syncs, or touches the timer or focus counting.
//!
//! - [`live::Calendar`] is the one running Calendar: active profile, browser round trip,
//!   refresher and sign-out hand-off. It wakes the window after every change.
//! - [`CalendarState`] is what the window keeps: the latest view, whether the panel is open.
//!   The root calls [`sync`] in `poll`.
//! - [`up_next`] is Today's strip with its Google Calendar panel; [`meeting_hint`] is Scene's
//!   "Meeting at 14:00" line.

pub mod config;
pub mod copy;
pub mod filter;
pub mod google;
pub mod live;
pub mod oauth;
pub mod service;
pub mod store;
mod view;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod ui_tests;

use rune::Tx;

pub use config::CalendarConfig;
pub use filter::Meeting;
pub use live::{Calendar, KEYRING_SERVICE};
pub use service::{CalendarService, CalendarView};
pub use view::{UpNext, meeting_hint, up_next};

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
    #[error(
        "Google didn't grant calendar access, so nothing was connected. Tick the calendar permission to connect."
    )]
    NotGranted,
    #[error(
        "Calendar access was removed in your Google Account, so Work Time stopped reading it. Connect again to see meetings."
    )]
    Revoked,
    #[error("The browser returned a response this connection didn't start, so it was ignored.")]
    StateMismatch,
    #[error("Google returned a token this app can't trust: {0}")]
    InvalidToken(String),
    #[error("Couldn't keep the calendar connection in the system keychain: {0}")]
    Storage(String),
}

/// What Calendar needs from the app state that holds it. The root implements it for
/// `AppState`.
pub trait Host: 'static {
    fn calendar(&self) -> &CalendarState;
    fn calendar_mut(&mut self) -> &mut CalendarState;
    /// Now on the app's clock, in epoch ms: which meetings are over, which run now.
    fn now_ms(&self) -> i64;
}

/// What the window keeps of Calendar. Never a token.
#[derive(Debug)]
pub struct CalendarState {
    live: Calendar,
    view: Option<CalendarView>,
    seen: Option<u64>,
    panel_open: bool,
    /// A connect that couldn't start, shown in the panel until the next action.
    error: Option<String>,
}

impl CalendarState {
    pub fn new(live: Calendar) -> Self {
        let mut state = CalendarState {
            live,
            view: None,
            seen: None,
            panel_open: false,
            error: None,
        };
        sync(&mut state);
        state
    }

    pub fn live(&self) -> &Calendar {
        &self.live
    }

    /// The view drawn now; `None` before the first [`sync`].
    pub fn view(&self) -> Option<&CalendarView> {
        self.view.as_ref()
    }

    /// The signed-in account changed (or signed out with `None`): from now on only that
    /// profile's Calendar is drawn. The previous account's view is replaced before the next
    /// frame, so Scene and Today never show another account's meetings.
    pub fn set_profile(&mut self, profile: Option<std::path::PathBuf>) {
        self.live.set_profile(profile);
        self.panel_open = false;
        self.error = None;
        sync(self);
    }
}

/// Picks up every change made since the last call (a finished connect or fetch on another
/// thread, a profile change). The root calls it in `poll`; true when the window should redraw.
pub fn sync(state: &mut CalendarState) -> bool {
    let revision = state.live.revision();
    if state.seen == Some(revision) {
        return false;
    }
    state.seen = Some(revision);
    let view = state.live.view();
    let changed = state.view.as_ref() != Some(&view);
    state.view = Some(view);
    changed
}

/// The next instant Calendar draws differently with no new data: a meeting starts (its "now"
/// tag and Scene's hint move on) or ends (it drops off the list), or the local day turns (a
/// "Tomorrow" tag goes). The root's `poll` redraws once the clock reaches it, also while the
/// timer is idle and clock-only snapshots draw nothing.
pub fn next_change(state: &CalendarState, now: i64) -> Option<i64> {
    let view = state.view.as_ref().filter(|v| v.status == "connected")?;
    let meetings = copy::upcoming(view, now);
    if meetings.is_empty() {
        return None;
    }
    meetings
        .iter()
        .flat_map(|m| [m.start_ms, m.end_ms])
        .filter(|&t| t > now)
        .chain(copy::next_local_midnight(now))
        .min()
}

/// The window came to the front (`on_window_focus` on the root element): a fetch, at most
/// every 30 s, off the window thread.
pub fn on_window_focus<S: Host>(s: &mut S, focused: bool) {
    if focused {
        s.calendar().live.refresh_in_background();
    }
}

const CONNECT_KEY: &str = "calendar/connect";
const CANCEL_KEY: &str = "calendar/cancel";

fn toggle_panel<S: Host>(s: &mut S, _: &mut Tx) {
    let c = s.calendar_mut();
    c.panel_open = !c.panel_open;
}

fn close_panel<S: Host>(s: &mut S, _: &mut Tx) {
    s.calendar_mut().panel_open = false;
}

/// Connect: opens Google's consent page in the browser (never logged, see
/// `Tx::open_url_redacted`) and waits for it on a worker thread.
fn connect<S: Host>(s: &mut S, tx: &mut Tx) {
    let live = s.calendar().live.clone();
    s.calendar_mut().error = None;
    match live.begin_connect() {
        Ok(Some(c)) => {
            let url = c.browser_url().to_string();
            let (generation, profile) = live.finish_in_background(c);
            let late = (live.clone(), profile.clone());
            let opened = tx.open_url_redacted_then(&url, move |_: &mut S, result, _| {
                if let Err(e) = result {
                    late.0.browser_failed(generation, &late.1, e.to_string());
                }
            });
            if let Err(e) = opened {
                live.browser_failed(generation, &profile, e.to_string());
            }
        }
        Ok(None) => {}
        Err(e) => s.calendar_mut().error = Some(e.to_string()),
    }
    sync(s.calendar_mut());
    if s.calendar()
        .view
        .as_ref()
        .is_some_and(|v| v.status == "pending")
    {
        tx.focus(CANCEL_KEY, true);
    }
}

fn cancel<S: Host>(s: &mut S, tx: &mut Tx) {
    s.calendar().live.cancel();
    sync(s.calendar_mut());
    tx.focus(CONNECT_KEY, true);
}

fn disconnect<S: Host>(s: &mut S, tx: &mut Tx) {
    s.calendar_mut().error = None;
    let _ = s.calendar().live.disconnect();
    sync(s.calendar_mut());
    tx.focus(CONNECT_KEY, true);
}
