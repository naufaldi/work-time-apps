//! Work Time's desktop shell on Rune: one app identity and one running instance, a main window
//! that hides on close and comes back, the tray, the mini window, Always on top, and
//! sleep/wake reconciliation, all over one timer.
//!
//! The root crate embeds a [`Shell`] in its state ([`Host`]) and calls [`install`] on its
//! [`rune::App`]. Every change to the timer runs on the [`timer::TimerService`] thread, the only
//! owner of the engine; windows and the tray read the snapshot it publishes.

#![forbid(unsafe_code)]

pub mod desktop;
pub mod identity;
pub mod lifecycle;
pub mod mini;
pub mod quit;
mod style;
pub mod timer;
pub mod tray;

use std::sync::Arc;

use work_time_core::mini::{MiniPrefs, MiniView};
use work_time_core::model::Snapshot;

pub use lifecycle::{Running, ShellConfig, install};
pub use timer::{AlertSink, Answer, Published, TimerHandle};

/// The root state type gives the shell its part of the state.
pub trait Host: 'static {
    fn shell(&self) -> &Shell;
    fn shell_mut(&mut self) -> &mut Shell;
    /// Takes in one publication from the timer, on the UI thread. Returns true when the windows
    /// should draw it. The root overrides it to bring its screens along and to leave an idle
    /// window at rest; it must still hand the publication to [`Shell::receive`].
    fn published(&mut self, published: Published, _: &mut rune::Tx) -> bool {
        self.shell_mut().receive(published);
        true
    }
}

/// What the windows show of the timer and the shell. Changed only by the timer's publications
/// and the shell's own handlers.
#[derive(Default)]
pub struct Shell {
    /// The latest snapshot; `None` until the timer has opened the profile.
    pub snapshot: Option<Snapshot>,
    /// The last command that failed, in words for the person.
    pub failure: Option<String>,
    /// The mini window's per-computer preference.
    pub mini: MiniView,
    /// The quit-during-focus confirmation is open in the main window.
    pub quit_prompt: bool,
    pub(crate) link: Option<Link>,
    pub(crate) last_mini_press: Option<f64>,
    /// Snapshot publications taken in so far, and the count an answer already shown reached:
    /// a publication from before that answer is older than what is drawn, so it is skipped.
    received: u64,
    answered: u64,
}

#[derive(Clone)]
pub(crate) struct Link {
    pub timer: TimerHandle,
    pub desktop: Arc<dyn desktop::Desktop>,
    pub prefs: Arc<MiniPrefs>,
}

impl Shell {
    /// Connects the state to a running timer and windows (done by [`install`]; tests use it to
    /// drive the shell headless).
    pub fn attach(
        &mut self,
        timer: TimerHandle,
        desktop: Arc<dyn desktop::Desktop>,
        prefs: Arc<MiniPrefs>,
    ) {
        self.mini = prefs.view();
        self.link = Some(Link {
            timer,
            desktop,
            prefs,
        });
    }

    /// The timer, for the screens' commands. `None` before [`install`].
    pub fn timer(&self) -> Option<&TimerHandle> {
        self.link.as_ref().map(|l| &l.timer)
    }

    /// Takes in one publication from the timer. Returns false for a snapshot older than an
    /// answer already shown ([`Shell::answered`]), which it skips.
    pub fn receive(&mut self, published: Published) -> bool {
        match published {
            Published::Snapshot(snap) => {
                self.received += 1;
                if self.received <= self.answered {
                    return false;
                }
                self.snapshot = Some(*snap);
                self.failure = None;
            }
            Published::Failed(msg) => self.failure = Some(msg),
        }
        true
    }

    /// Shows the answer to a command the window waited for ([`TimerHandle::apply_answer`])
    /// before its publication arrives. Publications up to and including that one are then
    /// skipped, so the window never steps back to an older snapshot.
    pub fn answered(&mut self, answer: Answer) {
        if answer.published <= self.received {
            return;
        }
        self.answered = answer.published;
        self.snapshot = Some(answer.snapshot);
        self.failure = None;
    }

    /// Shows the main window (the mini window's Open app).
    pub fn show_main(&self) {
        if let Some(link) = &self.link {
            link.desktop.show_main();
        }
    }

    /// Opens the one mini window (the main window's header button).
    pub fn open_mini(&self) {
        if let Some(link) = &self.link {
            link.desktop.open_mini();
        }
    }

    /// Saves Always on top, then applies it to the open mini window. A failed save changes
    /// neither the switch nor the window.
    pub fn set_always_on_top(&mut self, on: bool) {
        let Some(link) = self.link.clone() else {
            return;
        };
        match link.prefs.save_always_on_top(on) {
            Ok(view) => {
                self.mini = view;
                self.failure = None;
                link.desktop.set_mini_on_top(view.always_on_top);
            }
            Err(_) => self.failure = Some("Couldn't change Always on top. Try again.".into()),
        }
    }
}
