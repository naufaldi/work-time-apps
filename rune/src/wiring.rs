//! The state and event contract every Work Time screen plugs into.
//!
//! The root owns one [`AppState`]. Screens read it in their view and change it only by
//! sending an [`Event`] through [`dispatch`], so navigation and timer commands keep a single
//! owner. Surface names and shortcuts match the Tauri app's `App.tsx` on main.

use rune::{Key, KeyEvent};
use work_time_core::model::Snapshot;

use crate::engine::{Command, EngineLink, EngineStatus, Inbox, Update, redraws};

/// The four main surfaces of the Work Time window, in switch order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Surface {
    #[default]
    Today,
    Scene,
    History,
    Water,
}

impl Surface {
    pub const ALL: [Surface; 4] = [
        Surface::Today,
        Surface::Scene,
        Surface::History,
        Surface::Water,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Surface::Today => "Today",
            Surface::Scene => "Scene",
            Surface::History => "History",
            Surface::Water => "Water",
        }
    }

    /// Stable element key of this surface's switch item.
    pub fn nav_key(self) -> &'static str {
        match self {
            Surface::Today => "nav/today",
            Surface::Scene => "nav/scene",
            Surface::History => "nav/history",
            Surface::Water => "nav/water",
        }
    }
}

/// Everything the window shows. Sibling crates add their state as fields here through the
/// root integration owner; they never keep a second copy of the timer.
#[derive(Debug, Default)]
pub struct AppState {
    pub surface: Surface,
    /// The engine as last published by its owner. Read the snapshot with [`AppState::snapshot`].
    pub engine: EngineStatus,
    /// A refused or failed command, shown until dismissed.
    pub notice: Option<String>,
    inbox: Inbox,
    link: Option<Link>,
}

struct Link(Box<dyn EngineLink>);

impl std::fmt::Debug for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("EngineLink")
    }
}

impl AppState {
    /// Connects the engine owner. `connect` gets the inbox it answers through and returns where
    /// commands go. The window shows the engine as opening until the first update lands.
    pub fn attach(&mut self, connect: impl FnOnce(Inbox) -> Box<dyn EngineLink>) {
        self.link = Some(Link(connect(self.inbox.clone())));
        self.engine = EngineStatus::Opening;
    }

    /// The latest snapshot, once the profile is open.
    pub fn snapshot(&self) -> Option<&Snapshot> {
        match &self.engine {
            EngineStatus::Ready(snapshot) => Some(snapshot.as_ref()),
            _ => None,
        }
    }

    /// Where the engine owner's updates land; [`crate::app::spec`] gives it Rune's waker.
    pub fn inbox(&self) -> &Inbox {
        &self.inbox
    }
}

/// Every change a screen can ask the root for.
#[derive(Debug)]
pub enum Event {
    /// Show a surface (switch click, arrow keys).
    Navigate(Surface),
    /// `t` on Scene and `Esc` on Scene, History or Water: back to Today.
    BackToToday,
    /// A timer, to-do or water change, forwarded to the engine owner. The new snapshot arrives
    /// through [`poll`], never synchronously.
    Engine(Command),
    /// Hide the notice.
    DismissNotice,
}

/// Applies an event. Returns true when the state changed.
pub fn dispatch(state: &mut AppState, event: Event) -> bool {
    let next = match event {
        Event::Navigate(surface) => surface,
        Event::BackToToday => Surface::Today,
        Event::Engine(command) => {
            return match &state.link {
                Some(Link(link)) => {
                    link.send(command);
                    false
                }
                None => {
                    state.notice = Some(NOT_CONNECTED.into());
                    true
                }
            };
        }
        Event::DismissNotice => return state.notice.take().is_some(),
    };
    if state.surface == next {
        return false;
    }
    state.surface = next;
    true
}

pub const NOT_CONNECTED: &str = "The timer isn't connected in this build yet.";

/// Takes what the engine owner published since the last frame. Returns true when the window
/// needs to draw it.
pub fn poll(state: &mut AppState) -> bool {
    let mut changed = false;
    for update in state.inbox.drain() {
        changed |= match update {
            Update::Snapshot(next) => {
                let draws = match &state.engine {
                    EngineStatus::Ready(prev) => redraws(prev, &next),
                    _ => true,
                };
                state.engine = EngineStatus::Ready(next);
                draws
            }
            Update::OpenFailed(message) => {
                state.engine = EngineStatus::Failed(message);
                true
            }
            Update::Rejected(message) => {
                state.notice = Some(message);
                true
            }
        };
    }
    changed
}

/// Maps a window-level key to an event.
///
/// Mirrors main: `t` returns to Today only from Scene; `Esc` returns from Scene, History and
/// Water. Arrow keys inside the switch are handled by its roving focus group, which presses the
/// radio it moves to. Keys with a command modifier are left alone so platform shortcuts keep
/// working.
pub fn key_event(state: &AppState, key: &KeyEvent) -> Option<Event> {
    if key.mods.cmd || key.mods.ctrl || key.mods.alt {
        return None;
    }
    match &key.key {
        Key::Escape if state.surface != Surface::Today => Some(Event::BackToToday),
        Key::Text(t) if t.eq_ignore_ascii_case("t") && state.surface == Surface::Scene => {
            Some(Event::BackToToday)
        }
        _ => None,
    }
}
