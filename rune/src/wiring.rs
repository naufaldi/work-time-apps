//! The state and event contract every Work Time screen plugs into.
//!
//! The root owns one [`AppState`]. Screens read it in their view and change it only by
//! sending an [`Event`] through [`dispatch`], so navigation and, later, timer commands keep
//! a single owner. Surface names and shortcuts match the Tauri app's `App.tsx` on main.

use rune::{Key, KeyEvent};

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

    pub fn from_nav_key(key: &str) -> Option<Surface> {
        Surface::ALL.into_iter().find(|s| s.nav_key() == key)
    }

    fn index(self) -> usize {
        Surface::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }

    /// The neighbouring surface in switch order, wrapping like a radio group.
    pub fn step(self, forward: bool) -> Surface {
        let n = Surface::ALL.len();
        let i = self.index();
        Surface::ALL[if forward {
            (i + 1) % n
        } else {
            (i + n - 1) % n
        }]
    }
}

/// Everything the window shows. Sibling crates add their state as fields here through the
/// root integration follow-up; they never keep a second copy of the timer.
#[derive(Debug, Default)]
pub struct AppState {
    pub surface: Surface,
}

/// Every change a screen can ask the root for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// Show a surface (switch click, arrow keys).
    Navigate(Surface),
    /// `t` on Scene and `Esc` on Scene, History or Water: back to Today.
    BackToToday,
}

/// Applies an event. Returns true when the state changed.
pub fn dispatch(state: &mut AppState, event: Event) -> bool {
    let next = match event {
        Event::Navigate(surface) => surface,
        Event::BackToToday => Surface::Today,
    };
    if state.surface == next {
        return false;
    }
    state.surface = next;
    true
}

/// Maps a window-level key to an event, given which element had focus.
///
/// Mirrors main: `t` returns to Today only from Scene; `Esc` returns from Scene, History and
/// Water. Left/Right move between surfaces while a switch item has focus. Keys with a command
/// modifier are left alone so platform shortcuts keep working.
pub fn key_event(state: &AppState, key: &KeyEvent, focused: Option<&str>) -> Option<Event> {
    if key.mods.cmd || key.mods.ctrl || key.mods.alt {
        return None;
    }
    let on_switch = focused.and_then(Surface::from_nav_key).is_some();
    match &key.key {
        Key::Escape if state.surface != Surface::Today => Some(Event::BackToToday),
        Key::Text(t) if t.eq_ignore_ascii_case("t") && state.surface == Surface::Scene => {
            Some(Event::BackToToday)
        }
        Key::Left | Key::Up if on_switch => Some(Event::Navigate(state.surface.step(false))),
        Key::Right | Key::Down if on_switch => Some(Event::Navigate(state.surface.step(true))),
        _ => None,
    }
}
