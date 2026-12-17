//! Desktop notifications on Rune (NAU-429), ported from main's \`src-tauri/src/notify.rs\`,
//! \`src/views/Notifications.tsx\` and \`src/lib/notify.ts\` (b0015af).
//!
//! - [\`Notifications\`] is the one running service: the per-computer switch
//!   (\`<data>/notifications.json\`, on by default), the operating system's real answer, and the
//!   panel's actions on worker threads. It wakes the window after every change.
//! - [\`NotifySink\`] is the shell's \`AlertSink\`: the timer hands it the alerts the engine
//!   claimed (launch alerts first, once), and it posts each once or records it \`off\`.
//! - [\`bell\`] is the header's bell with its panel. The window keeps a [\`NotifyState\`]; the
//!   root calls [\`sync\`] in \`poll\`.
//! - Words and the alert copy stay in \`work_time_core::notify\`; water and timer rules stay in
//!   the engine, which decides which alerts exist.

pub mod copy;
pub mod live;
pub mod os;
pub mod sink;
mod view;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod ui_tests;

use rune::Tx;

pub use live::{Notice, Notifications, Panel};
pub use os::{Os, RuneOs, register_identity};
pub use sink::NotifySink;
pub use view::bell;

/// The root's state gives the bell its [\`NotifyState\`].
pub trait Host: 'static {
    fn notifications(&self) -> &NotifyState;
    fn notifications_mut(&mut self) -> &mut NotifyState;
}

/// What the window keeps of notifications.
#[derive(Debug)]
pub struct NotifyState {
    live: Notifications,
    panel: Option<Panel>,
    seen: Option<u64>,
    open: bool,
}

impl NotifyState {
    /// Starts reading the system's state on a worker thread.
    pub fn new(live: Notifications) -> Self {
        live.refresh();
        let mut state = NotifyState {
            live,
            panel: None,
            seen: None,
            open: false,
        };
        sync(&mut state);
        state
    }

    pub fn live(&self) -> &Notifications {
        &self.live
    }

    pub fn panel(&self) -> Option<&Panel> {
        self.panel.as_ref()
    }

    pub fn is_open(&self) -> bool {
        self.open
    }
}

/// Takes the service's latest state. True when the window should redraw.
pub fn sync(state: &mut NotifyState) -> bool {
    let revision = state.live.revision();
    if state.seen == Some(revision) {
        return false;
    }
    state.seen = Some(revision);
    let panel = state.live.panel();
    let changed = state.panel != panel;
    state.panel = panel;
    changed
}

/// The window came back to the front (say from System Settings): read the system again.
pub fn on_window_focus<S: Host>(s: &mut S, focused: bool) {
    if focused {
        s.notifications().live.refresh();
    }
}

fn toggle_panel<S: Host>(s: &mut S, _: &mut Tx) {
    let n = s.notifications_mut();
    n.open = !n.open;
    if n.open {
        n.live.refresh();
    } else {
        n.live.dismiss_notice();
    }
}

fn close_panel<S: Host>(s: &mut S, _: &mut Tx) {
    let n = s.notifications_mut();
    n.open = false;
    n.live.dismiss_notice();
}

fn flip<S: Host>(s: &mut S, _: &mut Tx) {
    let n = s.notifications();
    if let Some(p) = n.panel.as_ref().filter(|p| !p.busy) {
        n.live.set_enabled(!p.view.enabled);
    }
}

fn act<S: Host>(s: &mut S, action: copy::Action) {
    let live = &s.notifications().live;
    match action {
        copy::Action::Request => live.request(),
        copy::Action::Settings => live.open_settings(),
        copy::Action::Test => live.send_test(),
    };
}
