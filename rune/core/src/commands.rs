//! The typed boundary every surface calls (TRD §3.2): one function per command, over the
//! engine and a clock reading, with the same argument shapes the renderer sends. Each input
//! that changes the timer returns the alerts it claimed and the snapshot to draw, so a
//! surface never advances the timer itself.
//!
//! A surface that answers a person parses its input into these structs first: unknown fields
//! are refused, so a stale or hand-written payload can't slip an argument past the boundary.
use serde::Deserialize;

use crate::engine::Engine;
use crate::export::{Export, ExportFormat};
use crate::model::{Alert, CmdResult, CommandError, GapAnswer, HistoryWeek, Snapshot};
use crate::notify::NotifyPrefs;
use crate::water::{DrinkInput, Serving, WaterKind, WaterSettings};

/// What one input produced: the alerts to deliver, then what to draw.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub alerts: Vec<Alert>,
    pub snapshot: Snapshot,
}

/// Applies one input to the engine, then reads what to draw.
pub fn apply<F>(engine: &mut Engine, now: i64, f: F) -> CmdResult<Outcome>
where
    F: FnOnce(&mut Engine, i64) -> CmdResult<Vec<Alert>>,
{
    let alerts = f(engine, now)?;
    let snapshot = engine.snapshot(now)?;
    Ok(Outcome { alerts, snapshot })
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartFocusArgs {
    pub task_id: Option<String>,
    /// Category for the new session (P15); omitted means the default.
    pub category: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskCreateArgs {
    pub title: String,
    pub estimate: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskDoneArgs {
    pub task_id: String,
    pub done: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskRenameArgs {
    pub task_id: String,
    pub title: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskDeleteArgs {
    pub task_id: String,
}

/// The to-dos Start fresh offered, or the archived ones to restore (NAU-353).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskIdsArgs {
    pub task_ids: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExtraFocusArgs {
    pub gap_id: String,
    pub minutes: i64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LinkSessionArgs {
    pub session_id: String,
    /// The to-do the finished session belongs to; omitted or null makes it untitled.
    pub task_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionCategoryArgs {
    pub session_id: String,
    pub category: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResolveGapArgs {
    pub answer: GapAnswer,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HistoryArgs {
    /// Local day, `YYYY-MM-DD`.
    pub day: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WaterLogArgs {
    pub kind: WaterKind,
    /// The card being answered; omitted for a drink logged from the header or the Water tab.
    pub nudge_id: Option<String>,
    /// Log this saved serving; with neither this nor `ml`, the header's serving is logged.
    #[serde(default)]
    pub serving_id: Option<String>,
    /// Log this amount in ml instead of a serving.
    #[serde(default)]
    pub ml: Option<i64>,
    /// Optional label for an amount.
    #[serde(default)]
    pub name: Option<String>,
}

impl WaterLogArgs {
    pub fn drink(&self) -> DrinkInput {
        DrinkInput {
            serving_id: self.serving_id.clone(),
            ml: self.ml,
            name: self.name.clone(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WaterDrinkArgs {
    pub drink_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WaterServingsArgs {
    pub servings: Vec<Serving>,
    pub default_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WaterTargetArgs {
    pub drinks: Option<i64>,
    pub ml: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WaterHoursArgs {
    /// Minutes after local midnight; both or neither.
    pub from: Option<i64>,
    pub to: Option<i64>,
}

impl WaterHoursArgs {
    pub fn window(&self) -> CmdResult<Option<(i64, i64)>> {
        match (self.from, self.to) {
            (Some(a), Some(b)) => Ok(Some((a, b))),
            (None, None) => Ok(None),
            _ => Err(CommandError::Invalid(
                "Work hours need a start and an end.".into(),
            )),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WaterSettingsArgs {
    pub enabled: bool,
    pub interval_min: i64,
    pub target: Option<i64>,
    pub timed_min: Option<i64>,
}

impl From<WaterSettingsArgs> for WaterSettings {
    fn from(a: WaterSettingsArgs) -> Self {
        Self {
            enabled: a.enabled,
            interval_min: a.interval_min,
            target: a.target,
            timed_min: a.timed_min,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WaterUndoArgs {
    /// The just-logged drink the toast offered Undo for.
    pub drink_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SceneryArgs {
    pub scenery: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExportArgs {
    pub format: ExportFormat,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NotificationsSetArgs {
    pub enabled: bool,
}

/// The scheduler's 1 Hz input.
pub fn tick(engine: &mut Engine, now: i64) -> CmdResult<Outcome> {
    apply(engine, now, |e, now| e.tick(now))
}

/// First reconcile after the process starts.
pub fn launch(engine: &mut Engine, now: i64) -> CmdResult<Outcome> {
    apply(engine, now, |e, now| e.launch(now))
}

pub fn get_snapshot(engine: &mut Engine, now: i64) -> CmdResult<Outcome> {
    apply(engine, now, |_, _| Ok(Vec::new()))
}

pub fn start_focus(engine: &mut Engine, now: i64, args: StartFocusArgs) -> CmdResult<Outcome> {
    apply(engine, now, |e, now| {
        e.start_focus_in(now, args.task_id, args.category)
    })
}

pub fn pause(engine: &mut Engine, now: i64) -> CmdResult<Outcome> {
    apply(engine, now, |e, now| e.pause(now))
}

pub fn resume(engine: &mut Engine, now: i64) -> CmdResult<Outcome> {
    apply(engine, now, |e, now| e.resume(now))
}

pub fn finish(engine: &mut Engine, now: i64) -> CmdResult<Outcome> {
    apply(engine, now, |e, now| e.finish(now))
}

pub fn start_break(engine: &mut Engine, now: i64) -> CmdResult<Outcome> {
    apply(engine, now, |e, now| e.start_break(now))
}

pub fn confirm_quit(engine: &mut Engine, now: i64) -> CmdResult<Outcome> {
    apply(engine, now, |e, now| e.confirm_quit(now))
}

pub fn resolve_gap(engine: &mut Engine, now: i64, args: ResolveGapArgs) -> CmdResult<Outcome> {
    apply(engine, now, |e, now| e.resolve_gap(now, args.answer))
}

pub fn set_extra_focus(engine: &mut Engine, now: i64, args: ExtraFocusArgs) -> CmdResult<Outcome> {
    apply(engine, now, |e, _| {
        e.set_extra_focus(&args.gap_id, args.minutes)?;
        Ok(Vec::new())
    })
}

pub fn link_session(engine: &mut Engine, now: i64, args: LinkSessionArgs) -> CmdResult<Outcome> {
    apply(engine, now, |e, _| {
        e.link_session(&args.session_id, args.task_id.as_deref())?;
        Ok(Vec::new())
    })
}

pub fn set_session_category(
    engine: &mut Engine,
    now: i64,
    args: SessionCategoryArgs,
) -> CmdResult<Outcome> {
    apply(engine, now, |e, _| {
        e.set_session_category(&args.session_id, &args.category)?;
        Ok(Vec::new())
    })
}

pub fn task_create(engine: &mut Engine, now: i64, args: TaskCreateArgs) -> CmdResult<Outcome> {
    apply(engine, now, |e, now| {
        e.task_create(now, &args.title, args.estimate)?;
        Ok(Vec::new())
    })
}

pub fn task_set_done(engine: &mut Engine, now: i64, args: TaskDoneArgs) -> CmdResult<Outcome> {
    apply(engine, now, |e, now| {
        e.task_set_done(now, &args.task_id, args.done)?;
        Ok(Vec::new())
    })
}

pub fn task_rename(engine: &mut Engine, now: i64, args: TaskRenameArgs) -> CmdResult<Outcome> {
    apply(engine, now, |e, _| {
        e.task_rename(&args.task_id, &args.title)?;
        Ok(Vec::new())
    })
}

pub fn task_delete(engine: &mut Engine, now: i64, args: TaskDeleteArgs) -> CmdResult<Outcome> {
    apply(engine, now, |e, _| {
        e.task_delete(&args.task_id)?;
        Ok(Vec::new())
    })
}

pub fn tasks_archive(engine: &mut Engine, now: i64, args: TaskIdsArgs) -> CmdResult<Outcome> {
    apply(engine, now, |e, now| {
        e.tasks_archive(now, &args.task_ids)?;
        Ok(Vec::new())
    })
}

pub fn tasks_restore(engine: &mut Engine, now: i64, args: TaskIdsArgs) -> CmdResult<Outcome> {
    apply(engine, now, |e, _| {
        e.tasks_restore(&args.task_ids)?;
        Ok(Vec::new())
    })
}

pub fn set_scenery(engine: &mut Engine, now: i64, args: SceneryArgs) -> CmdResult<Outcome> {
    apply(engine, now, |e, _| {
        e.set_scenery(&args.scenery)?;
        Ok(Vec::new())
    })
}

pub fn water_log(engine: &mut Engine, now: i64, args: WaterLogArgs) -> CmdResult<Outcome> {
    apply(engine, now, |e, now| {
        e.water_drink(now, args.kind, args.nudge_id.as_deref(), &args.drink())?;
        Ok(Vec::new())
    })
}

pub fn water_undo(engine: &mut Engine, now: i64, args: WaterUndoArgs) -> CmdResult<Outcome> {
    apply(engine, now, |e, now| {
        e.water_undo(now, &args.drink_id)?;
        Ok(Vec::new())
    })
}

pub fn water_remove(engine: &mut Engine, now: i64, args: WaterDrinkArgs) -> CmdResult<Outcome> {
    apply(engine, now, |e, now| {
        e.water_remove(now, &args.drink_id)?;
        Ok(Vec::new())
    })
}

pub fn water_restore(engine: &mut Engine, now: i64, args: WaterDrinkArgs) -> CmdResult<Outcome> {
    apply(engine, now, |e, now| {
        e.water_restore(now, &args.drink_id)?;
        Ok(Vec::new())
    })
}

pub fn water_servings(
    engine: &mut Engine,
    now: i64,
    args: WaterServingsArgs,
) -> CmdResult<Outcome> {
    apply(engine, now, |e, _| {
        e.water_servings(args.servings, &args.default_id)?;
        Ok(Vec::new())
    })
}

pub fn water_target(engine: &mut Engine, now: i64, args: WaterTargetArgs) -> CmdResult<Outcome> {
    apply(engine, now, |e, _| {
        e.water_target(args.drinks, args.ml)?;
        Ok(Vec::new())
    })
}

pub fn water_hours(engine: &mut Engine, now: i64, args: WaterHoursArgs) -> CmdResult<Outcome> {
    apply(engine, now, |e, _| {
        e.water_hours(args.window()?)?;
        Ok(Vec::new())
    })
}

pub fn water_settings(
    engine: &mut Engine,
    now: i64,
    args: WaterSettingsArgs,
) -> CmdResult<Outcome> {
    apply(engine, now, |e, now| {
        e.water_settings(now, args.into())?;
        Ok(Vec::new())
    })
}

/// US-119: the week and day History draws for one local day.
pub fn history_query(engine: &Engine, now: i64, args: HistoryArgs) -> CmdResult<HistoryWeek> {
    engine.history(&args.day, now)
}

/// US-121: the active profile's finished work, ready to save.
pub fn export_data(engine: &Engine, now: i64, args: ExportArgs) -> CmdResult<Export> {
    engine.export(args.format, now)
}

/// The per-computer notification switch. Turning it on is the person asking for alerts; the
/// operating system's own permission is read by the shell.
pub fn notifications_set(prefs: &NotifyPrefs, args: NotificationsSetArgs) -> CmdResult<()> {
    prefs.set_enabled(args.enabled)
}
