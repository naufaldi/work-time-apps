//! Today: the editorial ledger of to-dos beside the one live timer (Scene & Ledger).
//!
//! The engine stays the only owner of the timer and the to-dos. This screen keeps only what a
//! person is in the middle of (a draft, the estimate, an open dialog, a toast) in
//! [`TodayState`], and asks for every change with a [`TodayCommand`] through [`Host::run`].
//! Nothing here starts, pauses or resets the timer except the controls that say so.

mod archive;
mod copy;
mod edit;
mod ledger;
#[cfg(test)]
mod tests;
mod tidy;

use std::collections::BTreeSet;

use rune::{Cx, El, ScrollSpec, TextEdit, col};
use work_time_core::commands::{
    self, Outcome, StartFocusArgs, TaskCreateArgs, TaskDeleteArgs, TaskDoneArgs, TaskIdsArgs,
    TaskRenameArgs,
};
use work_time_core::engine::Engine;
use work_time_core::model::{CmdResult, CommandError, Snapshot};
use wt_ui::{SelectState, Toast, Ui, toasts, with_layer};

pub use copy::{Live, live};
pub use tidy::{escape, leave};

/// Every change Today asks for. Each maps to one `work_time_core::commands` call in
/// [`execute`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TodayCommand {
    AddTask {
        title: String,
        estimate: i64,
    },
    SetDone {
        task_id: String,
        done: bool,
    },
    Rename {
        task_id: String,
        title: String,
    },
    Delete {
        task_id: String,
    },
    /// Tidy up: delete every marked to-do together.
    DeleteMarked {
        task_ids: Vec<String>,
    },
    /// Start a focus, on a to-do or untitled (Play, "Start focus without a task", "Start next
    /// focus").
    StartFocus {
        task_id: Option<String>,
    },
    Pause,
    Resume,
    /// "Finish now, count as partial".
    Finish,
    StartBreak,
    /// Start fresh: archive the to-dos it offered.
    Archive {
        task_ids: Vec<String>,
    },
    /// Restore from Archive, or Undo a Start fresh.
    Restore {
        task_ids: Vec<String>,
    },
}

/// Runs one command on the engine at `now` and returns the alerts it claimed (for the root to
/// deliver) and the snapshot to draw.
pub fn execute(engine: &mut Engine, now: i64, command: &TodayCommand) -> CmdResult<Outcome> {
    match command.clone() {
        TodayCommand::AddTask { title, estimate } => commands::task_create(
            engine,
            now,
            TaskCreateArgs {
                title,
                estimate: Some(estimate),
            },
        ),
        TodayCommand::SetDone { task_id, done } => {
            commands::task_set_done(engine, now, TaskDoneArgs { task_id, done })
        }
        TodayCommand::Rename { task_id, title } => {
            commands::task_rename(engine, now, TaskRenameArgs { task_id, title })
        }
        TodayCommand::Delete { task_id } => {
            commands::task_delete(engine, now, TaskDeleteArgs { task_id })
        }
        TodayCommand::DeleteMarked { task_ids } => {
            commands::tasks_delete(engine, now, TaskIdsArgs { task_ids })
        }
        TodayCommand::StartFocus { task_id } => commands::start_focus(
            engine,
            now,
            StartFocusArgs {
                task_id,
                category: None,
            },
        ),
        TodayCommand::Pause => commands::pause(engine, now),
        TodayCommand::Resume => commands::resume(engine, now),
        TodayCommand::Finish => commands::finish(engine, now),
        TodayCommand::StartBreak => commands::start_break(engine, now),
        TodayCommand::Archive { task_ids } => {
            commands::tasks_archive(engine, now, TaskIdsArgs { task_ids })
        }
        TodayCommand::Restore { task_ids } => {
            commands::tasks_restore(engine, now, TaskIdsArgs { task_ids })
        }
    }
}

/// What Today needs from the app state that holds it. The root implements it for `AppState`.
pub trait Host: 'static {
    /// The engine's latest snapshot.
    fn snapshot(&self) -> &Snapshot;
    /// Now on the engine's clock, in epoch ms, for the live countdown and toasts.
    fn now_ms(&self) -> i64;
    fn today(&self) -> &TodayState;
    fn today_mut(&mut self) -> &mut TodayState;
    /// Runs `command` (usually through [`execute`]), delivers its alerts and publishes its
    /// snapshot. An error is shown to the person as a toast.
    fn run(&mut self, command: TodayCommand) -> Result<(), CommandError>;
    /// Show the Scene surface (after Play, or the row's Scene button).
    fn open_scene(&mut self);
    /// What the Calendar shows beside the tools row (Up next), if anything.
    fn up_next(&self, _ui: &Ui, _layer: &mut Vec<El>) -> Option<Beside> {
        None
    }
    /// What AI limits shows there, under Calendar's.
    fn ai_limits(&self, _ui: &Ui, _layer: &mut Vec<El>) -> Option<Beside> {
        None
    }
}

/// Something another module draws by the tools row.
pub enum Beside {
    /// A bare control at the end of the tools row.
    Trigger(El),
    /// A full-width strip on its own line under the tools row.
    Strip(El),
}

const TOAST_MS: i64 = 2_200;
const UNDO_TOAST_MS: i64 = 6_000;

#[derive(Clone, Debug, PartialEq, Eq)]
struct ToastItem {
    id: u64,
    message: String,
    /// Undo restores these to-dos.
    undo: Option<Vec<String>>,
    until_ms: i64,
}

/// A form error, shown only while the field still holds the text it was about.
#[derive(Clone, Debug, PartialEq, Eq)]
struct FieldError {
    text: String,
    message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditMode {
    Rename,
    Delete,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct EditState {
    task_id: String,
    /// The saved title the draft started from; a draft still equal to it is untouched.
    base: String,
    error: Option<FieldError>,
    mode: EditMode,
    deleting: bool,
}

/// What a person is in the middle of on Today. Never a copy of the timer or the to-dos.
pub struct TodayState {
    draft: TextEdit,
    estimate: i64,
    estimate_menu: SelectState,
    error: Option<FieldError>,
    edit: Option<EditState>,
    edit_draft: TextEdit,
    archive_open: bool,
    /// The to-dos marked for deletion while Tidy up is on.
    tidy: Option<BTreeSet<String>>,
    /// The to-do title, or mark while tidying, that holds the ledger's one Tab stop.
    roving: Option<String>,
    toast: Option<ToastItem>,
    next_toast: u64,
}

impl Default for TodayState {
    fn default() -> Self {
        TodayState {
            draft: TextEdit::new(""),
            estimate: 2,
            estimate_menu: SelectState::new(),
            error: None,
            edit: None,
            edit_draft: TextEdit::new(""),
            archive_open: false,
            tidy: None,
            roving: None,
            toast: None,
            next_toast: 0,
        }
    }
}

impl std::fmt::Debug for TodayState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TodayState")
            .field("draft", &self.draft.text)
            .field("estimate", &self.estimate)
            .field("edit", &self.edit)
            .field("archive_open", &self.archive_open)
            .field("tidy", &self.tidy)
            .field("toast", &self.toast)
            .finish_non_exhaustive()
    }
}

impl TodayState {
    /// A toast is showing, so the window redraws as the clock moves to take it down on time.
    pub fn has_toast(&self) -> bool {
        self.toast.is_some()
    }

    fn show_toast(&mut self, message: impl Into<String>, undo: Option<Vec<String>>, now: i64) {
        self.next_toast += 1;
        let until_ms = now
            + if undo.is_some() {
                UNDO_TOAST_MS
            } else {
                TOAST_MS
            };
        self.toast = Some(ToastItem {
            id: self.next_toast,
            message: message.into(),
            undo,
            until_ms,
        });
    }
}

/// Brings Today's view state in line with a new snapshot. The root calls it whenever it
/// publishes one (ticks, sync, other surfaces); Today's own commands call it too.
///
/// A to-do deleted elsewhere closes its edit dialog with a toast; a rename synced from another
/// computer replaces an untouched draft so Save can't undo it. A marked to-do that is gone or now
/// in focus loses its mark.
pub fn sync(state: &mut TodayState, snapshot: &Snapshot, now: i64) {
    if let Some(edit) = state.edit.as_mut() {
        match snapshot.tasks.iter().find(|t| t.id == edit.task_id) {
            None => {
                let quiet = edit.deleting;
                state.edit = None;
                if !quiet {
                    state.show_toast("That to-do was deleted on another computer.", None, now);
                }
            }
            Some(task) if task.title != edit.base => {
                if state.edit_draft.text == edit.base {
                    state.edit_draft = TextEdit::new(task.title.clone());
                }
                edit.base = task.title.clone();
            }
            Some(_) => {}
        }
    }
    tidy::sync(&mut state.tidy, snapshot);
    if let Some(id) = &state.roving
        && !snapshot.tasks.iter().any(|t| &t.id == id)
    {
        state.roving = None;
    }
}

/// Runs a command; on failure shows the engine's message as a toast. True when it ran.
fn act<S: Host>(s: &mut S, command: TodayCommand) -> bool {
    let result = s.run(command);
    let now = s.now_ms();
    match result {
        Ok(()) => {
            let snapshot = s.snapshot().clone();
            sync(s.today_mut(), &snapshot, now);
            true
        }
        Err(e) => {
            s.today_mut().show_toast(e.to_string(), None, now);
            false
        }
    }
}

/// The Today screen: `fn(&AppState, &mut Cx<AppState>) -> El` once `AppState: Host`.
pub fn view<S: Host>(s: &S, cx: &mut Cx<S>) -> El {
    let ui = Ui::install(cx);
    let mut layer = Vec::new();
    let ledger = ledger::ledger(s, &ui, &mut layer);
    edit::dialog(s, &ui, &mut layer);
    archive::panel(s, &ui, &mut layer);
    if let Some(t) = s.today().toast.as_ref().filter(|t| t.until_ms > s.now_ms()) {
        let key = format!("today-{}", t.id);
        let items = [Toast {
            key: &key,
            message: &t.message,
            action: t.undo.as_ref().map(|_| "Undo"),
        }];
        layer.push(toasts(&ui, &items, 24.0, |s: &mut S, _: &str, _| {
            let Some(ids) = s.today_mut().toast.take().and_then(|t| t.undo) else {
                return;
            };
            act(s, TodayCommand::Restore { task_ids: ids });
        }));
    }
    let page = col()
        .key("today")
        .role("region")
        .label("Today")
        .w_full()
        .h_full()
        .fill(ui.c.paper)
        .child(wt_ui::display::ruled_paper(&ui, ui.height).absolute(0.0, 0.0))
        .child(
            col()
                .key("today/scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(ledger),
        );
    with_layer(page, layer)
}
