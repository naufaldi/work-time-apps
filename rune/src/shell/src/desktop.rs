//! The window side of the shell: show the main window, the one mini window, Always on top and
//! quit. The timer thread and the tray thread call it, so everything here is thread-safe and
//! only queues requests on Rune's handles; nothing waits on the operating system.

use std::sync::{Arc, Mutex};

use rune::{AppHandle, SharedWindowSpec, WindowHandle, WindowOptions};
use work_time_core::mini::MiniPrefs;

use crate::Host;

/// What the timer and the tray may ask of the windows.
pub trait Desktop: Send + Sync {
    /// Show the main window, restored and in front (from hidden, minimised or behind).
    fn show_main(&self);
    /// Show the one mini window, creating it the first time. Never makes a second one.
    fn open_mini(&self);
    /// Apply Always on top to the mini window if it exists (a new one opens with the saved value).
    fn set_mini_on_top(&self, on: bool);
    /// Ask to quit, through the same consent a Cmd-Q or a window-manager quit goes through.
    fn request_quit(&self);
    /// Show the main window with the quit-during-focus question open.
    fn ask_quit(&self);
    /// Quit now (the quit step still runs in `on_quit`).
    fn quit_now(&self);
}

pub const MINI_KEY: &str = work_time_core::mini::LABEL;
pub const MINI_TITLE: &str = "Work Time · mini";
pub const MINI_SIZE: (f32, f32) = (320.0, 188.0);

/// [`Desktop`] over the running Rune app.
pub struct RuneDesktop<S: Host> {
    app: AppHandle<S>,
    prefs: Arc<MiniPrefs>,
    /// The mini window once opened. The lock covers check-and-create, which only queues the
    /// window on Rune's event loop, so two opens at once (tray and main window) make one.
    mini: Mutex<Option<WindowHandle>>,
}

impl<S: Host> RuneDesktop<S> {
    pub fn new(app: AppHandle<S>, prefs: Arc<MiniPrefs>) -> Self {
        Self {
            app,
            prefs,
            mini: Mutex::new(None),
        }
    }
}

/// The mini window's spec: fixed size, OS decorations, hides on close, opens with the saved
/// Always on top.
pub fn mini_spec<S: Host>(always_on_top: bool) -> SharedWindowSpec<S> {
    let mut options = WindowOptions::default();
    options.resizable = false;
    options.always_on_top = always_on_top;
    SharedWindowSpec::new(MINI_KEY, MINI_TITLE, MINI_SIZE, crate::mini::view::<S>)
        .options(options)
        .keep_running()
}

impl<S: Host> Desktop for RuneDesktop<S> {
    fn show_main(&self) {
        self.app.open();
    }

    fn open_mini(&self) {
        let mut slot = self.mini.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(window) = slot.as_ref().filter(|w| !w.is_closed()) {
            window.open();
            window.focus();
            return;
        }
        let on_top = self.prefs.view().always_on_top;
        *slot = Some(self.app.open_shared_window(mini_spec::<S>(on_top)));
    }

    fn set_mini_on_top(&self, on: bool) {
        let slot = self.mini.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(window) = slot.as_ref().filter(|w| !w.is_closed()) {
            window.set_always_on_top(on);
        }
    }

    fn request_quit(&self) {
        self.app.request_quit();
    }

    fn ask_quit(&self) {
        self.app
            .update(|s: &mut S, _| s.shell_mut().quit_prompt = true);
        self.app.open();
    }

    fn quit_now(&self) {
        self.app.quit();
    }
}
