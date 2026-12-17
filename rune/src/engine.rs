//! The root's side of the one timer engine.
//!
//! The engine itself (profile open, the once-a-second tick, alert delivery) has exactly one owner:
//! the desktop shell's timer service (NAU-423). The root never opens a profile or ticks. It only
//! keeps the latest [`EngineStatus`] on [`crate::wiring::AppState`], forwards typed [`Command`]s to
//! the owner through an [`EngineLink`], and takes the owner's [`Update`]s in `AppSpec::poll`.
//! Alerts never pass through here, so launch alerts stay with the owner's alert sink.

use std::sync::{Arc, Mutex, PoisonError};

use rune::Waker;
use work_time_core::commands::{
    self, ExtraFocusArgs, LinkSessionArgs, Outcome, ResolveGapArgs, SceneryArgs,
    SessionCategoryArgs, StartFocusArgs, TaskCreateArgs, TaskDeleteArgs, TaskDoneArgs, TaskIdsArgs,
    TaskRenameArgs, WaterDrinkArgs, WaterHoursArgs, WaterLogArgs, WaterServingsArgs,
    WaterSettingsArgs, WaterTargetArgs, WaterUndoArgs,
};
use work_time_core::engine::Engine;
use work_time_core::model::{CmdResult, Snapshot};

/// What the window knows about the engine. Screens read the snapshot only through this.
#[derive(Debug, Default)]
pub enum EngineStatus {
    /// No engine owner is attached (the shell is not wired in yet).
    #[default]
    Detached,
    /// The owner is opening the profile; no snapshot yet.
    Opening,
    /// The latest snapshot the owner published.
    Ready(Box<Snapshot>),
    /// The profile could not be opened. The message is shown to the person.
    Failed(String),
}

/// A change a screen asks of the engine. Each maps to one call in
/// `work_time_core::commands`; the owner runs it through its single apply funnel.
#[derive(Debug)]
pub enum Command {
    StartFocus(StartFocusArgs),
    Pause,
    Resume,
    Finish,
    StartBreak,
    ResolveGap(ResolveGapArgs),
    SetExtraFocus(ExtraFocusArgs),
    LinkSession(LinkSessionArgs),
    SetSessionCategory(SessionCategoryArgs),
    TaskCreate(TaskCreateArgs),
    TaskSetDone(TaskDoneArgs),
    TaskRename(TaskRenameArgs),
    TaskDelete(TaskDeleteArgs),
    TasksArchive(TaskIdsArgs),
    TasksRestore(TaskIdsArgs),
    SetScenery(SceneryArgs),
    WaterLog(WaterLogArgs),
    WaterUndo(WaterUndoArgs),
    WaterRemove(WaterDrinkArgs),
    WaterRestore(WaterDrinkArgs),
    WaterServings(WaterServingsArgs),
    WaterTarget(WaterTargetArgs),
    WaterHours(WaterHoursArgs),
    WaterSettings(WaterSettingsArgs),
}

impl Command {
    /// Runs the command on the engine. Only the engine owner calls this, inside its funnel, and
    /// delivers the returned alerts and publishes the snapshot as it does for a tick.
    pub fn run(self, engine: &mut Engine, now: i64) -> CmdResult<Outcome> {
        match self {
            Command::StartFocus(a) => commands::start_focus(engine, now, a),
            Command::Pause => commands::pause(engine, now),
            Command::Resume => commands::resume(engine, now),
            Command::Finish => commands::finish(engine, now),
            Command::StartBreak => commands::start_break(engine, now),
            Command::ResolveGap(a) => commands::resolve_gap(engine, now, a),
            Command::SetExtraFocus(a) => commands::set_extra_focus(engine, now, a),
            Command::LinkSession(a) => commands::link_session(engine, now, a),
            Command::SetSessionCategory(a) => commands::set_session_category(engine, now, a),
            Command::TaskCreate(a) => commands::task_create(engine, now, a),
            Command::TaskSetDone(a) => commands::task_set_done(engine, now, a),
            Command::TaskRename(a) => commands::task_rename(engine, now, a),
            Command::TaskDelete(a) => commands::task_delete(engine, now, a),
            Command::TasksArchive(a) => commands::tasks_archive(engine, now, a),
            Command::TasksRestore(a) => commands::tasks_restore(engine, now, a),
            Command::SetScenery(a) => commands::set_scenery(engine, now, a),
            Command::WaterLog(a) => commands::water_log(engine, now, a),
            Command::WaterUndo(a) => commands::water_undo(engine, now, a),
            Command::WaterRemove(a) => commands::water_remove(engine, now, a),
            Command::WaterRestore(a) => commands::water_restore(engine, now, a),
            Command::WaterServings(a) => commands::water_servings(engine, now, a),
            Command::WaterTarget(a) => commands::water_target(engine, now, a),
            Command::WaterHours(a) => commands::water_hours(engine, now, a),
            Command::WaterSettings(a) => commands::water_settings(engine, now, a),
        }
    }
}

/// What the engine owner reports back to the window.
#[derive(Debug)]
pub enum Update {
    /// After the profile opened, after every tick and after every command.
    Snapshot(Box<Snapshot>),
    /// The profile could not be opened.
    OpenFailed(String),
    /// A command was refused or failed; the engine state is unchanged.
    Rejected(String),
}

/// The engine owner as the window sees it: somewhere to send commands. The owner answers
/// through the [`Inbox`] it was given when it was attached.
pub trait EngineLink {
    fn send(&self, command: Command);
}

/// Updates from the engine owner's thread, waiting for the next `poll`. Cloning shares it.
#[derive(Clone, Default)]
pub struct Inbox {
    queue: Arc<Mutex<Vec<Update>>>,
    waker: Arc<Mutex<Option<Waker>>>,
}

impl Inbox {
    /// Queues an update and wakes the window so `poll` picks it up even while it rests.
    pub fn push(&self, update: Update) {
        self.queue
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(update);
        let waker = self
            .waker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(wake) = waker {
            wake();
        }
    }

    pub fn set_waker(&self, waker: Waker) {
        *self.waker.lock().unwrap_or_else(PoisonError::into_inner) = Some(waker);
    }

    pub(crate) fn drain(&self) -> Vec<Update> {
        std::mem::take(&mut *self.queue.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl std::fmt::Debug for Inbox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Inbox")
    }
}

/// True when `next` would draw differently from `prev`. An idle snapshot whose only change is
/// the clock draws nothing new, so an idle window stays at rest instead of redrawing every
/// second. Every running phase counts from the clock, so any change there redraws.
pub(crate) fn redraws(prev: &Snapshot, next: &Snapshot) -> bool {
    if prev.phase == "idle" && next.phase == "idle" {
        let clock_only = Snapshot {
            now_ms: prev.now_ms,
            ..next.clone()
        };
        return clock_only != *prev;
    }
    prev != next
}
