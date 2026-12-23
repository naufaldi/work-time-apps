//! AI limits: what Codex, Claude Code and agy say is left in each window and when it resets
//! (US-301 to US-303, D12, P10).
//!
//! Off per tool until the person switches it on, kept on this computer, and never part of the
//! timer, Activity, History or sync. `work_time_quota` does the reading; it never touches a
//! tool's credentials.
//!
//! - [`live::Limits`] is the one running service: the switches, the checks on worker threads and
//!   the latest readings. It wakes the window after every change.
//! - [`LimitsState`] is what the window keeps. The root calls [`sync`] in `poll`.
//! - [`beside`] is Today's part: a quiet control while everything is off, otherwise a strip,
//!   each with the AI limits panel.

pub mod copy;
pub mod live;
mod view;

#[cfg(test)]
mod tests;

use std::io::{Read, Write};

use rune::Tx;
use work_time_quota::{Tool, capture};

pub use copy::ToolView;
pub use live::Limits;
pub use view::beside;

/// The root's state gives AI limits its [`LimitsState`] and the app's clock.
pub trait Host: 'static {
    fn limits(&self) -> &LimitsState;
    fn limits_mut(&mut self) -> &mut LimitsState;
    fn now_ms(&self) -> i64;
}

/// What the window keeps of AI limits.
#[derive(Debug)]
pub struct LimitsState {
    live: Limits,
    tools: Vec<ToolView>,
    error: Option<String>,
    open: bool,
    /// Today shows the strip. Settled only while the panel is closed, so switching a tool on
    /// doesn't move the panel from under the pointer.
    strip: bool,
    copied: Option<bool>,
}

impl LimitsState {
    pub fn new(live: Limits) -> Self {
        LimitsState {
            live,
            tools: Vec::new(),
            error: None,
            open: false,
            strip: false,
            copied: None,
        }
    }

    pub fn live(&self) -> &Limits {
        &self.live
    }
}

/// Brings the words in line with the latest readings and the clock: a reading turns unknown
/// when it gets old or its window resets, with nothing new read. True when the window should
/// redraw.
pub fn sync(state: &mut LimitsState, now: i64) -> bool {
    state.live.follow_claude(now);
    let (tools, error) = state.live.view(now);
    let strip = if state.open {
        state.strip
    } else {
        tools.iter().any(|t| t.on)
    };
    let changed = (&tools, &error, strip) != (&state.tools, &state.error, state.strip);
    (state.tools, state.error, state.strip) = (tools, error, strip);
    changed
}

/// The window came to the front: Codex is asked again when its reading is getting old.
pub fn on_window_focus<S: Host>(s: &mut S, focused: bool) {
    if focused {
        s.limits().live.came_back(s.now_ms());
    }
}

fn refresh<S: Host>(s: &mut S) {
    let now = s.now_ms();
    sync(s.limits_mut(), now);
}

fn toggle_panel<S: Host>(s: &mut S, _: &mut Tx) {
    let l = s.limits_mut();
    l.open = !l.open;
    l.copied = None;
    refresh(s);
}

fn close_panel<S: Host>(s: &mut S, _: &mut Tx) {
    let l = s.limits_mut();
    l.open = false;
    l.copied = None;
    refresh(s);
}

fn flip<S: Host>(s: &mut S, tool: Tool) {
    let live = &s.limits().live;
    live.set_on(tool, !live.is_on(tool));
    refresh(s);
}

fn check_now<S: Host>(s: &mut S, _: &mut Tx) {
    s.limits().live.check_all();
    refresh(s);
}

fn copy_setting<S: Host>(s: &mut S, tx: &mut Tx) {
    tx.copy_then(s.limits().live.claude_setting(), |s: &mut S, done, _| {
        s.limits_mut().copied = Some(done.is_ok());
    });
}

/// `work-time --claude-statusline`: Claude Code runs it with its status line input. It keeps the
/// limits for Work Time when Claude is switched on there, and prints them for Claude Code.
pub fn claude_statusline() {
    let mut input = Vec::new();
    let read = std::io::stdin()
        .take(capture::INPUT_MAX)
        .read_to_end(&mut input);
    if read.is_err() {
        return;
    }
    let now = wt_shell::timer::system_clock()();
    let line = capture::status_line(&input, &wt_shell::lifecycle::data_dir(), now);
    let _ = writeln!(std::io::stdout(), "{line}");
}
