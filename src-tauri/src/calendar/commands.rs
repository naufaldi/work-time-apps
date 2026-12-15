//! Tauri glue: narrow commands, a `calendar://state` event carrying a [`CalendarView`], and
//! the refresher (every 5 minutes while the app runs, and when the window regains focus).
//! Calendar belongs to the signed-in app account (P20); signed out, it makes no calls.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager};

use super::google;
use super::service::{CalendarService, CalendarView};
use super::CalendarError;
use crate::auth::Tokens;
use crate::model::{CmdResult, CommandError};
use crate::session::Session;
use crate::shell::{clock_now, AppState};

pub const CALENDAR_EVENT: &str = "calendar://state";

fn service(app: &AppHandle) -> tauri::State<'_, CalendarService> {
    app.state::<CalendarService>()
}

/// The signed-in account's profile folder, or `None` when no account is signed in.
fn active_profile(app: &AppHandle) -> Option<PathBuf> {
    let session = app.state::<Session>();
    (session.view().status == "signedIn").then(|| session.active_profile_dir())
}

fn current_view(app: &AppHandle) -> CalendarView {
    service(app).view(active_profile(app).as_deref(), clock_now(app))
}

pub fn publish(app: &AppHandle) {
    let _ = app.emit(CALENDAR_EVENT, current_view(app));
}

#[tauri::command]
pub fn calendar_state(app: AppHandle) -> CalendarView {
    current_view(&app)
}

#[tauri::command]
pub fn calendar_connect(app: AppHandle) -> CmdResult<CalendarView> {
    let svc = service(&app);
    let Some(profile) = active_profile(&app) else {
        return Err(CommandError::NotAllowed(
            CalendarError::SignedOut.to_string(),
        ));
    };
    let gen = match svc.begin_connect(Some(&profile)) {
        Ok(Some(gen)) => gen,
        Ok(None) => return Ok(current_view(&app)),
        Err(e @ (CalendarError::Unconfigured(_) | CalendarError::SignedOut)) => {
            return Err(CommandError::NotAllowed(e.to_string()))
        }
        Err(e) => return Err(CommandError::Storage(e.to_string())),
    };
    let config = svc
        .config()
        .map_err(|e| CommandError::NotAllowed(e.to_string()))?;
    publish(&app);
    let worker = app.clone();
    std::thread::spawn(move || {
        let svc = service(&worker);
        let stale = || !svc.is_current(gen);
        let result = (|| {
            let pending = google::begin(&config, None)?;
            if stale() {
                return Err(CalendarError::Cancelled);
            }
            crate::session::open_browser(&worker, pending.browser_url.as_str())
                .map_err(|e| CalendarError::Network(e.to_string()))?;
            let code = pending.wait(&stale, google::CONNECT_TIMEOUT)?;
            if stale() {
                return Err(CalendarError::Cancelled);
            }
            google::exchange(&config, &pending, &code, clock_now(&worker))
        })();
        let ok = svc
            .finish_connect(&profile, gen, result, clock_now(&worker))
            .is_ok();
        publish(&worker);
        if ok {
            refresh(&worker, true);
        }
    });
    Ok(current_view(&app))
}

#[tauri::command]
pub fn calendar_cancel(app: AppHandle) -> CalendarView {
    service(&app).cancel();
    publish(&app);
    current_view(&app)
}

#[tauri::command]
pub fn calendar_disconnect(app: AppHandle) -> CmdResult<CalendarView> {
    let Some(profile) = active_profile(&app) else {
        return Ok(current_view(&app));
    };
    let result = service(&app).disconnect(&profile);
    publish(&app);
    result.map_err(|e| CommandError::Storage(e.to_string()))?;
    Ok(current_view(&app))
}

/// Called when the window regains focus; the fetch itself runs off the command thread.
#[tauri::command]
pub fn calendar_refresh(app: AppHandle) -> CalendarView {
    let worker = app.clone();
    std::thread::spawn(move || refresh(&worker, true));
    current_view(&app)
}

/// Fetches when due and publishes the result. Never runs two fetches at once.
pub fn refresh(app: &AppHandle, on_focus: bool) {
    let svc = service(app);
    let profile = active_profile(app);
    let Some(ticket) = svc.begin_fetch(profile.as_deref(), clock_now(app), on_focus) else {
        return;
    };
    let Ok(config) = svc.config() else {
        return;
    };
    let gen = ticket.generation;
    let outcome =
        CalendarService::run_fetch(&config, &ticket, clock_now(app), &|| svc.is_current(gen));
    svc.complete_fetch(ticket, outcome, clock_now(app));
    publish(app);
}

pub fn start_refresher(app: AppHandle) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(1000));
        if app.state::<AppState>().exiting.load(Ordering::SeqCst) {
            break;
        }
        refresh(&app, false);
    });
}

/// A Calendar grant removed from this computer at sign-out, still to be revoked at Google.
pub struct PendingRevoke {
    tokens: Tokens,
    signout_seq: u64,
}

/// App sign-out (US-130), before the sign-out is recorded: the account's Calendar token and
/// meetings leave this computer and any in-flight connect or fetch is invalidated. An error
/// stops the sign-out with nothing changed.
pub fn forget_for_sign_out(
    app: &AppHandle,
    profile: &Path,
) -> Result<Option<PendingRevoke>, String> {
    service(app)
        .forget(profile)
        .map(|found| {
            found.map(|(tokens, signout_seq)| PendingRevoke {
                tokens,
                signout_seq,
            })
        })
        .map_err(|e| e.to_string())
}

/// After a completed sign-out: revokes the grant at Google, best effort. If Google can't be
/// reached, the signed-out app says access may stay active, until another account signs in.
pub fn revoke_after_sign_out(app: &AppHandle, pending: Option<PendingRevoke>) {
    let Some(pending) = pending else {
        return;
    };
    let Ok(config) = service(app).config() else {
        return;
    };
    let app = app.clone();
    std::thread::spawn(move || {
        if google::revoke(&config, &pending.tokens).is_ok() {
            return;
        }
        let shown = service(&app).set_notice(
            pending.signout_seq,
            "Couldn't reach Google, so the signed-out account's Calendar access may stay active in its Google Account. It can be removed from that account's third-party access page.".into(),
        );
        if shown {
            publish(&app);
        }
    });
}
