//! Newer Work Time versions, for the copy the Windows per-user setup installed (NAU-903).
//!
//! - [`live::Updates`] is the one running service: the checks, the download and the update that
//!   is ready. `work_time_update` does the reading and decides what may run.
//! - [`UpdatesState`] is what the window keeps. The root calls [`sync`] in `poll`.
//! - [`chip`] is the bar's part, there only while an update needs the person, with its panel.
//!   [`about`] is the Account panel's version line.
//!
//! Nothing downloads or installs until the person asks, and an update never ends a session.

pub mod copy;
pub mod live;
mod view;

#[cfg(test)]
mod tests;

use rune::Tx;
use work_time_update::apply::{FLAG, Job, Windows};
use work_time_update::installed::{self, Edition};
use work_time_update::release;

pub use live::{Updates, View};
pub use view::{about, chip, shown};

/// The root's state gives updates their [`UpdatesState`] and the app's clock.
pub trait Host: 'static {
    fn updates(&self) -> &UpdatesState;
    fn updates_mut(&mut self) -> &mut UpdatesState;
    fn now_ms(&self) -> i64;
    /// Whether no focus or break is under way, as the window last saw it.
    fn resting(&self) -> bool;
    /// Closes the app for `job`, unless the timer says a session is under way.
    fn restart(&mut self, job: Job);
    /// Closes the Account panel, so two panels never overlap.
    fn leave_account(&mut self);
}

/// What the window keeps of updates.
#[derive(Debug)]
pub struct UpdatesState {
    live: Updates,
    view: View,
    open: bool,
}

impl UpdatesState {
    pub fn new(live: Updates) -> Self {
        let view = live.view(0);
        UpdatesState {
            open: view.edition == Edition::StandIn && view.stage.version().is_some(),
            view,
            live,
        }
    }

    pub fn live(&self) -> &Updates {
        &self.live
    }
}

/// Starts a check when one is due and takes in what the service found. True when the window
/// should redraw.
pub fn sync(state: &mut UpdatesState, now: i64) -> bool {
    state.live.tick(now);
    let view = state.live.view(now);
    let changed = view != state.view;
    state.view = view;
    changed
}

fn refresh<S: Host>(s: &mut S) {
    let now = s.now_ms();
    sync(s.updates_mut(), now);
}

fn toggle_panel<S: Host>(s: &mut S, _: &mut Tx) {
    s.updates_mut().open = !s.updates().open;
}

fn close_panel<S: Host>(s: &mut S, _: &mut Tx) {
    s.updates_mut().open = false;
}

fn show<S: Host>(s: &mut S, _: &mut Tx) {
    s.leave_account();
    s.updates_mut().open = true;
}

fn check<S: Host>(s: &mut S, _: &mut Tx) {
    s.updates().live.check(s.now_ms());
    refresh(s);
}

fn later<S: Host>(s: &mut S, _: &mut Tx) {
    s.updates().live.later(s.now_ms());
    s.updates_mut().open = false;
    refresh(s);
}

fn download<S: Host>(s: &mut S, _: &mut Tx) {
    s.updates().live.download(s.now_ms());
    refresh(s);
}

fn cancel<S: Host>(s: &mut S, _: &mut Tx) {
    s.updates().live.cancel();
    refresh(s);
}

fn restart<S: Host>(s: &mut S, _: &mut Tx) {
    if let Some(job) = s.updates().live.ready() {
        s.restart(job);
    }
    refresh(s);
}

/// The offered version's page, or every release when there is none.
fn open_page<S: Host>(s: &mut S, tx: &mut Tx) {
    let url = match s.updates().view.stage.version() {
        Some(version) => release::page(version),
        None => release::all_pages(),
    };
    let _ = tx.open_url(&url);
}

/// `work-time --apply-update …`: the copy in the updates folder that swaps the closed app.
/// Any other copy started this way, or one with no update to do, just ends. Returns false when
/// the program was started for anything else.
pub fn apply_if_asked() -> bool {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_none_or(|a| a != FLAG) {
        return false;
    }
    let data = wt_shell::lifecycle::data_dir();
    let job = std::env::current_exe()
        .ok()
        .and_then(|me| Job::asked(args, &me, &data.join("updates"), installed::entry()));
    if let Some(job) = job {
        let trust = live::trust(&data);
        if trust.ready() {
            let _ = job.apply(&*trust, &Windows);
        }
    }
    true
}
