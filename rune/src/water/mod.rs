//! Water: the Glass summary, amounts and servings, personal goals, today's drinks with
//! reversible removal, and the Rhythm reminder controls; plus the header's one-click drop and
//! the quiet "Water?" card every surface shows (PRD D10, P8, US-118; NAU-363).
//!
//! The engine stays the only owner of drinks, servings, targets and reminders. Water never
//! opens the database: it asks the engine's owner for each change with a [`WaterRequest`]
//! through [`Host::send`]. The owner runs [`execute`] inside its one command funnel, publishes
//! the outcome like any command, and hands the [`WaterReply`] back through [`receive`]. The reply
//! carries the water state right after that change, so a toast names exactly the drink it logged
//! or removed and its Undo acts on that drink. This screen keeps only what a person is in the
//! middle of in [`WaterState`]: the amount being picked, open folds, field drafts, a toast and
//! the glass's motion.
//!
//! Ported from main's `src/views/Water.tsx`, `WaterLog.tsx`, `WaterSummary.tsx`,
//! `src/lib/water.ts`, `water-motion.ts` and `water-log.ts` (b0015af).

pub mod copy;
mod header;
pub mod motion;
mod page;
#[cfg(test)]
mod tests;

use std::collections::HashMap;

use rune::{Cx, El, TextEdit, Tx, WakeKey};
use work_time_core::commands::{
    self, Outcome, WaterDrinkArgs, WaterHoursArgs, WaterLogArgs, WaterServingsArgs,
    WaterSettingsArgs, WaterTargetArgs, WaterUndoArgs,
};
use work_time_core::engine::Engine;
use work_time_core::model::{CmdResult, CommandError, Snapshot};
use work_time_core::water::{Serving, WaterKind, WaterView};
use wt_ui::{SelectState, Toast, Ui, toasts, with_layer};

pub use header::{header, nudge};

use copy::{drink_label, drink_time, format_ml, water_summary};
use motion::{Motion, levels_of, retarget, still};

/// The amount stepper and slider's range and step, in ml (main's `SLIDER_*`).
pub const AMOUNT_MIN: i64 = 10;
pub const AMOUNT_MAX: i64 = 1000;
pub const AMOUNT_STEP: i64 = 10;
/// Most servings a profile keeps (the engine's `SERVINGS_MAX`).
pub const SERVINGS_MAX: usize = 12;

const TOAST_S: f64 = 2.2;
const UNDO_TOAST_S: f64 = 6.0;

/// "WTOA": the wake that takes a toast down.
const TOAST_WAKE: WakeKey = WakeKey::new(0x5754_4f41);
/// "WGLS": the next frame of the glass's motion.
const MOTION_WAKE: WakeKey = WakeKey::new(0x5747_4c53);

/// One change Water asks of the engine. Each maps to one `work_time_core::commands` call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WaterAction {
    /// Log a drink: a saved serving, an amount, or (neither) the serving the header logs.
    Log {
        serving_id: Option<String>,
        ml: Option<i64>,
    },
    /// Answer the open "Water?" card.
    Answer { nudge_id: String, kind: WaterKind },
    /// Take back a just-logged drink (the toast's Undo).
    Undo { drink_id: String },
    /// Remove one of today's drinks.
    Remove { drink_id: String },
    /// Put a just-removed drink back (the toast's Undo).
    Restore { drink_id: String },
    /// Rename one serving, resize it, or both.
    ServingEdit {
        id: String,
        name: Option<String>,
        ml: Option<i64>,
    },
    /// Add a serving; `make_default` also picks it for the header drop.
    ServingAdd {
        serving: Serving,
        make_default: bool,
    },
    /// Take one serving out; the header falls back to the first when it was the picked one.
    ServingDelete { id: String },
    /// Pick the serving the header drop logs.
    ServingDefault { id: String },
    /// No target, a number of drinks, or an amount in ml.
    Target {
        drinks: Option<i64>,
        ml: Option<i64>,
    },
    /// Work hours as minutes after local midnight, or any time.
    Hours { window: Option<(i64, i64)> },
    /// Break reminders on or off, their interval, and timed reminders (off or every N min).
    Reminders {
        enabled: bool,
        interval_min: i64,
        timed_min: Option<i64>,
    },
}

/// What Water asks of the engine's owner. `seq` comes back on the reply; `profile` is the
/// profile the window was showing when it asked, so a request held across a profile switch is
/// refused instead of landing in the profile now open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaterRequest {
    pub seq: u64,
    pub profile: String,
    pub action: WaterAction,
}

/// The owner's answer to one [`WaterRequest`]: the water state right after it, or why it
/// was refused (the engine is unchanged then).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaterReply {
    pub seq: u64,
    pub result: Result<Box<WaterView>, String>,
}

/// What [`execute`] hands the owner: the reply for the window and, when the change worked, the
/// outcome to publish (its snapshot) and whose alerts to deliver, like any command.
#[derive(Debug)]
pub struct Answer {
    pub reply: WaterReply,
    pub outcome: Option<Outcome>,
}

/// Applies one edit to the servings as the engine has them now, then saves the list through
/// the same core validation as any servings change. Each edit reads the latest saved list, so
/// an edit waiting behind another one lands on top of it instead of overwriting it.
fn change_servings(
    engine: &mut Engine,
    now: i64,
    edit: impl FnOnce(&mut WaterView) -> Result<(), String>,
) -> CmdResult<Outcome> {
    let mut w = engine.snapshot(now)?.water;
    if let Err(message) = edit(&mut w) {
        return Err(CommandError::Invalid(message));
    }
    commands::water_servings(
        engine,
        now,
        WaterServingsArgs {
            servings: w.servings,
            default_id: w.default_serving_id,
        },
    )
}

/// Runs one request on the engine at `now`. Only the engine's owner calls this, inside its
/// single apply funnel.
pub fn execute(engine: &mut Engine, now: i64, request: WaterRequest) -> Answer {
    let WaterRequest {
        seq,
        profile,
        action,
    } = request;
    if profile != engine.profile() {
        return Answer {
            reply: WaterReply {
                seq,
                result: Err(copy::OTHER_PROFILE.to_string()),
            },
            outcome: None,
        };
    }
    let ran = match action {
        WaterAction::Log { serving_id, ml } => commands::water_log(
            engine,
            now,
            WaterLogArgs {
                kind: WaterKind::Drank,
                nudge_id: None,
                serving_id,
                ml,
                name: None,
            },
        ),
        WaterAction::Answer { nudge_id, kind } => commands::water_log(
            engine,
            now,
            WaterLogArgs {
                kind,
                nudge_id: Some(nudge_id),
                serving_id: None,
                ml: None,
                name: None,
            },
        ),
        WaterAction::Undo { drink_id } => {
            commands::water_undo(engine, now, WaterUndoArgs { drink_id })
        }
        WaterAction::Remove { drink_id } => {
            commands::water_remove(engine, now, WaterDrinkArgs { drink_id })
        }
        WaterAction::Restore { drink_id } => {
            commands::water_restore(engine, now, WaterDrinkArgs { drink_id })
        }
        WaterAction::ServingEdit { id, name, ml } => change_servings(engine, now, |w| {
            let Some(s) = w.servings.iter_mut().find(|s| s.id == id) else {
                return Err(copy::SERVING_GONE.to_string());
            };
            if let Some(name) = name {
                s.name = name;
            }
            if let Some(ml) = ml {
                s.ml = ml;
            }
            Ok(())
        }),
        WaterAction::ServingAdd {
            serving,
            make_default,
        } => change_servings(engine, now, |w| {
            if w.servings.iter().any(|s| s.id == serving.id) {
                return Err(copy::SERVING_TAKEN.to_string());
            }
            if make_default {
                w.default_serving_id = serving.id.clone();
            }
            w.servings.push(serving);
            Ok(())
        }),
        WaterAction::ServingDelete { id } => change_servings(engine, now, |w| {
            let Some(i) = w.servings.iter().position(|s| s.id == id) else {
                return Err(copy::SERVING_GONE.to_string());
            };
            w.servings.remove(i);
            if w.default_serving_id == id
                && let Some(first) = w.servings.first()
            {
                w.default_serving_id = first.id.clone();
            }
            Ok(())
        }),
        WaterAction::ServingDefault { id } => change_servings(engine, now, |w| {
            if !w.servings.iter().any(|s| s.id == id) {
                return Err(copy::SERVING_GONE.to_string());
            }
            w.default_serving_id = id;
            Ok(())
        }),
        WaterAction::Target { drinks, ml } => {
            commands::water_target(engine, now, WaterTargetArgs { drinks, ml })
        }
        WaterAction::Hours { window } => commands::water_hours(
            engine,
            now,
            WaterHoursArgs {
                from: window.map(|w| w.0),
                to: window.map(|w| w.1),
            },
        ),
        WaterAction::Reminders {
            enabled,
            interval_min,
            timed_min,
        } => {
            let target = match engine.snapshot(now) {
                Ok(s) => s.water.target,
                Err(e) => {
                    return Answer {
                        reply: WaterReply {
                            seq,
                            result: Err(e.to_string()),
                        },
                        outcome: None,
                    };
                }
            };
            commands::water_settings(
                engine,
                now,
                WaterSettingsArgs {
                    enabled,
                    interval_min,
                    target,
                    timed_min,
                },
            )
        }
    };
    match ran {
        Ok(outcome) => Answer {
            reply: WaterReply {
                seq,
                result: Ok(Box::new(outcome.snapshot.water.clone())),
            },
            outcome: Some(outcome),
        },
        Err(e) => Answer {
            reply: WaterReply {
                seq,
                result: Err(e.to_string()),
            },
            outcome: None,
        },
    }
}

/// What Water needs from the app state that holds it. The root implements it for `AppState`.
pub trait Host: 'static {
    /// The engine's latest snapshot.
    fn snapshot(&self) -> &Snapshot;
    /// Now on the engine's clock, in epoch ms.
    fn now_ms(&self) -> i64;
    fn water(&self) -> &WaterState;
    fn water_mut(&mut self) -> &mut WaterState;
    /// Hands a request to the engine's owner. Its reply comes back through [`receive`].
    fn send(&mut self, request: WaterRequest);
    /// Whether the Water surface is the one shown: its glass moves only while it is seen.
    fn water_shown(&self) -> bool;
    /// Show the Water surface (the header's arrow).
    fn open_water(&mut self);
}

/// Why a request went out, so its reply says the right thing.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Purpose {
    /// A drink logged from the header or the Water tab: toast with Undo.
    Log,
    Answer,
    Undo,
    /// A drink removed from the list, named as the list showed it.
    Remove {
        drink_id: String,
        what: String,
    },
    Restore,
    /// Save as a serving: open Your servings to rename it.
    SavedServing,
    /// Pick the serving the header drop logs.
    HeaderServing,
    Quiet,
}

#[derive(Clone, Debug, PartialEq)]
struct ToastItem {
    id: u64,
    message: String,
    undo: Option<WaterAction>,
    /// Window clock (seconds) it comes down at.
    until: f64,
}

/// A field being typed in, and the saved value it started from.
#[derive(Debug)]
struct Draft {
    base: String,
    edit: TextEdit,
}

/// What a person is in the middle of on Water. Never a copy of the engine's water data.
pub struct WaterState {
    profile: Option<String>,
    next_seq: u64,
    pending: HashMap<u64, Purpose>,
    /// The amount picked and the serving it came from; None follows the header's serving.
    amount: Option<(i64, Option<String>)>,
    servings_open: bool,
    guide_open: bool,
    drafts: HashMap<String, Draft>,
    toast: Option<ToastItem>,
    next_toast: u64,
    motion: Option<Motion>,
    /// Window clock of the last motion step, while the glass is moving.
    stepped: Option<f64>,
    was_shown: bool,
    /// Ids handed out by "Save as a serving" and "+ Add a serving".
    minted: u64,
    interval_menu: SelectState,
    timed_menu: SelectState,
}

impl Default for WaterState {
    fn default() -> Self {
        WaterState {
            profile: None,
            next_seq: 0,
            pending: HashMap::new(),
            amount: None,
            servings_open: false,
            guide_open: false,
            drafts: HashMap::new(),
            toast: None,
            next_toast: 0,
            motion: None,
            stepped: None,
            was_shown: false,
            minted: 0,
            interval_menu: SelectState::new(),
            timed_menu: SelectState::new(),
        }
    }
}

impl std::fmt::Debug for WaterState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WaterState")
            .field("amount", &self.amount)
            .field("pending", &self.pending.len())
            .field("toast", &self.toast.as_ref().map(|t| &t.message))
            .finish_non_exhaustive()
    }
}

impl WaterState {
    /// A request is out with the engine's owner and its answer hasn't landed.
    pub fn is_waiting(&self) -> bool {
        !self.pending.is_empty()
    }

    /// The toast on screen, if any.
    pub fn toast(&self) -> Option<&str> {
        self.toast.as_ref().map(|t| t.message.as_str())
    }

    fn busy(&self, purpose: &Purpose) -> bool {
        self.pending.values().any(|p| p == purpose)
    }

    /// This drink was asked to be removed and the owner hasn't answered yet.
    pub fn removing(&self, drink_id: &str) -> bool {
        self.pending
            .values()
            .any(|p| matches!(p, Purpose::Remove { drink_id: id, .. } if id == drink_id))
    }

    fn show_toast(&mut self, message: String, undo: Option<WaterAction>, clock: f64) {
        self.next_toast += 1;
        let until = clock
            + if undo.is_some() {
                UNDO_TOAST_S
            } else {
                TOAST_S
            };
        self.toast = Some(ToastItem {
            id: self.next_toast,
            message,
            undo,
            until,
        });
    }

    fn draft(&self, field: &str) -> Option<&Draft> {
        self.drafts.get(field)
    }
}

fn usual(w: &WaterView) -> Option<&Serving> {
    w.servings
        .iter()
        .find(|s| s.id == w.default_serving_id)
        .or(w.servings.first())
}

/// The amount on the picker and the serving it came from.
fn picked(w: &WaterView, state: &WaterState) -> (i64, Option<String>) {
    match &state.amount {
        Some(a) => a.clone(),
        None => usual(w).map_or((250, None), |u| (u.ml, Some(u.id.clone()))),
    }
}

/// The saved serving the picked amount is: the one picked if it still holds that amount, else
/// any with the same amount.
fn matching<'a>(w: &'a WaterView, state: &WaterState) -> Option<&'a Serving> {
    let (amount, id) = picked(w, state);
    w.servings
        .iter()
        .find(|s| Some(&s.id) == id.as_ref() && s.ml == amount)
        .or_else(|| w.servings.iter().find(|s| s.ml == amount))
}

/// Sends one change and remembers why.
fn request<S: Host>(s: &mut S, action: WaterAction, purpose: Purpose) {
    let w = s.water_mut();
    w.next_seq += 1;
    let seq = w.next_seq;
    w.pending.insert(seq, purpose);
    let profile = s.snapshot().profile.clone();
    s.send(WaterRequest {
        seq,
        profile,
        action,
    });
}

/// Logs a drink and offers Undo on it; one at a time, as main's `useLogDrink`.
fn log<S: Host>(s: &mut S, serving_id: Option<String>, ml: Option<i64>) {
    if s.water().busy(&Purpose::Log) {
        return;
    }
    request(s, WaterAction::Log { serving_id, ml }, Purpose::Log);
}

fn mint_id<S: Host>(s: &mut S) -> String {
    let now = s.now_ms();
    loop {
        let w = s.water_mut();
        w.minted += 1;
        let id = format!("s-{:x}{:02x}", now.rem_euclid(1 << 40), w.minted % 256);
        if !s.snapshot().water.servings.iter().any(|x| x.id == id) {
            return id;
        }
    }
}

/// Takes the engine owner's answer: a toast for what it did, or why it was refused. An answer
/// to a question asked for another profile is dropped. True when the window needs to draw it.
pub fn receive<S: Host>(s: &mut S, reply: WaterReply, tx: &mut Tx) -> bool {
    let Some(purpose) = s.water_mut().pending.remove(&reply.seq) else {
        return false;
    };
    let clock = tx.clock();
    let after = match reply.result {
        Ok(after) => after,
        Err(message) => {
            s.water_mut().show_toast(message, None, clock);
            tx.wake_at_key(TOAST_WAKE, clock + TOAST_S);
            return true;
        }
    };
    let summary = water_summary(&after);
    let (message, undo) = match purpose {
        Purpose::Log => {
            let Some(id) = after.last_drink_id.clone() else {
                return true;
            };
            let what = after.drinks.iter().find(|d| d.id == id).map_or_else(
                || "Drink".to_string(),
                |d| match (&d.name, d.ml) {
                    (Some(n), Some(ml)) if !n.is_empty() => {
                        format!("{n} · {}", format_ml(ml as f64))
                    }
                    _ => drink_label(d.name.as_deref(), d.ml),
                },
            );
            (
                format!("{what} logged · {summary}"),
                Some(WaterAction::Undo { drink_id: id }),
            )
        }
        Purpose::Undo => (format!("Drink undone · {summary}"), None),
        Purpose::Remove { drink_id, what } => (
            format!("{what} removed · {summary}"),
            Some(WaterAction::Restore { drink_id }),
        ),
        Purpose::Restore => (format!("Back in · {summary}"), None),
        Purpose::SavedServing => {
            s.water_mut().servings_open = true;
            ("Saved · rename it under Your servings".to_string(), None)
        }
        Purpose::HeaderServing => {
            let name = after
                .servings
                .iter()
                .find(|s| s.id == after.default_serving_id)
                .map_or_else(|| "that serving".to_string(), |s| s.name.clone());
            (format!("Header drop now logs {name}"), None)
        }
        Purpose::Answer | Purpose::Quiet => {
            follow(s);
            return true;
        }
    };
    let has_undo = undo.is_some();
    s.water_mut().show_toast(message, undo, clock);
    tx.wake_at_key(
        TOAST_WAKE,
        clock + if has_undo { UNDO_TOAST_S } else { TOAST_S },
    );
    follow(s);
    true
}

/// Moves untouched field drafts to the saved values and drops drafts of servings gone.
fn follow<S: Host>(s: &mut S) {
    let saved = page::field_values(&s.snapshot().water);
    let w = s.water_mut();
    w.drafts.retain(|k, _| saved.contains_key(k));
    for (field, value) in saved {
        match w.drafts.get_mut(&field) {
            Some(d) if d.base == value => {}
            Some(d) => {
                if d.edit.text == d.base {
                    d.edit = TextEdit::new(value.clone());
                }
                d.base = value;
            }
            None => {
                w.drafts.insert(
                    field,
                    Draft {
                        edit: TextEdit::new(value.clone()),
                        base: value,
                    },
                );
            }
        }
    }
}

/// Brings Water in line with the latest snapshot. The root calls it from every `poll`, on any
/// surface (it is cheap): another profile's view state is dropped, drafts follow the saved
/// values, a toast comes down when its time is up, and while Water is shown the glass moves
/// one frame toward the new levels. Hidden, or on first sight, the glass lands at once. True
/// when it changed what the window draws.
pub fn poll<S: Host>(s: &mut S, tx: &mut Tx) -> bool {
    let mut changed = false;
    let profile = s.snapshot().profile.clone();
    match s.water().profile.as_deref() {
        None => {
            s.water_mut().profile = Some(profile);
            changed = true;
        }
        Some(known) if known != profile => {
            let w = s.water_mut();
            let seq = w.next_seq;
            let minted = w.minted;
            *w = WaterState {
                profile: Some(profile),
                next_seq: seq,
                minted,
                ..WaterState::default()
            };
            changed = true;
        }
        Some(_) => {}
    }
    follow(s);
    let clock = tx.clock();
    if let Some(t) = &s.water().toast {
        if t.until <= clock + 1e-6 {
            s.water_mut().toast = None;
            changed = true;
        } else {
            tx.wake_at_key(TOAST_WAKE, t.until);
        }
    }
    let to = levels_of(&s.snapshot().water);
    let shown = s.water_shown();
    let w = s.water_mut();
    let instant = !shown || !w.was_shown || w.motion.is_none();
    w.was_shown = shown;
    let current = w.motion.unwrap_or_else(|| still(to));
    let mut next = retarget(current, to, instant);
    if motion::resting(&next) {
        w.stepped = None;
    } else {
        let dt = w.stepped.map_or(0.0, |at| (clock - at).min(0.064));
        next = motion::advance(next, dt);
        w.stepped = Some(clock);
        if !motion::resting(&next) {
            tx.wake_at_key(MOTION_WAKE, clock + 1.0 / 60.0);
        }
    }
    if w.motion != Some(next) {
        w.motion = Some(next);
        changed = true;
    }
    changed
}

/// The toasts and the "Water?" card, drawn above whichever surface is shown. The root calls
/// it from every surface's view and passes the layer it hands to `with_layer`.
pub fn overlay<S: Host>(s: &S, ui: &Ui, layer: &mut Vec<El>) {
    if let Some(card) = nudge(s, ui) {
        layer.push(card);
    }
    if let Some(t) = &s.water().toast {
        let key = format!("water-{}", t.id);
        let items = [Toast {
            key: &key,
            message: &t.message,
            action: t.undo.as_ref().map(|_| "Undo"),
        }];
        layer.push(toasts(ui, &items, 24.0, |s: &mut S, _: &str, _| {
            let Some(action) = s.water_mut().toast.take().and_then(|t| t.undo) else {
                return;
            };
            let purpose = match action {
                WaterAction::Restore { .. } => Purpose::Restore,
                _ => Purpose::Undo,
            };
            request(s, action, purpose);
        }));
    }
}

/// The Water screen: `fn(&AppState, &mut Cx<AppState>) -> El` once `AppState: Host`. It
/// draws its own overlay; the root adds [`overlay`] only on the other surfaces.
pub fn view<S: Host>(s: &S, cx: &mut Cx<S>) -> El {
    let ui = Ui::install(cx);
    let mut layer = Vec::new();
    let body = page::page(s, &ui, &mut layer);
    overlay(s, &ui, &mut layer);
    with_layer(body, layer)
}

/// Opens "Your servings", as its fold does.
pub fn open_servings(state: &mut WaterState) {
    state.servings_open = true;
}

/// Opens "Why there's no default amount", as its fold does.
pub fn open_guide(state: &mut WaterState) {
    state.guide_open = true;
}

/// Removes one of today's drinks, naming it as the list showed it. A press on a drink already
/// on its way out is ignored, so the row's one removal keeps its single Undo.
fn remove<S: Host>(s: &mut S, drink_id: String) {
    if s.water().removing(&drink_id) {
        return;
    }
    let Some(d) = s.snapshot().water.drinks.iter().find(|d| d.id == drink_id) else {
        return;
    };
    let what = format!(
        "{} at {}",
        drink_label(d.name.as_deref(), d.ml),
        drink_time(d.at)
    );
    request(
        s,
        WaterAction::Remove {
            drink_id: drink_id.clone(),
        },
        Purpose::Remove { drink_id, what },
    );
}
