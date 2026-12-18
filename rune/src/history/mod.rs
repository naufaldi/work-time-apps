//! History: the Mon–Sun week strip, one day's sentence, summary, totals, categories and
//! timeline, and the edits one finished focus allows (US-110, US-119, US-120, P15).
//!
//! The engine stays the only owner of finished work. History never opens the database: it asks
//! the engine's owner for a week with a [`HistoryRequest`] through [`Host::send`], and the
//! answer comes back later as a [`HistoryReply`] through [`receive`]. The owner runs
//! [`execute`] inside its one command funnel. This screen keeps only what a person is looking at
//! or typing in [`HistoryState`].
//!
//! Ported from main's `src/views/History.tsx`, `HistorySummary.tsx`, `src/ui/DayStrip.tsx`,
//! `src/lib/format.ts`, `src/lib/edits.ts` and `src/lib/history.ts` (b0015af).

mod copy;
mod edit;
mod page;
#[cfg(test)]
mod tests;

use rune::{Cx, El, TextEdit, Tx, WakeKey};
use work_time_core::commands::{
    self, ExtraFocusArgs, HistoryArgs, LinkSessionArgs, Outcome, SessionCategoryArgs,
};
use work_time_core::engine::Engine;
use work_time_core::model::{HistoryEntry, HistoryWeek, Snapshot};
use wt_ui::{SelectState, Ui, with_layer};

pub use copy::*;

/// How long a load runs before the loading art shows, so quick loads never flash (main's
/// `LOADING_DELAY_MS`).
pub const LOADING_DELAY_S: f64 = 0.2;

/// How many weeks in a row may come back for another profile or day before History says so.
const STRAY_LIMIT: u8 = 3;

/// "HIST": the wake that shows the loading art once a load turns slow.
const SLOW_WAKE: WakeKey = WakeKey::new(0x4849_5354);

/// One change to a finished focus. Each maps to one `work_time_core::commands` call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HistoryEdit {
    /// Link the whole session to a to-do, or to none (US-120).
    LinkSession {
        session_id: String,
        task_id: Option<String>,
    },
    /// Rename the session's category (P15).
    SetCategory {
        session_id: String,
        category: String,
    },
    /// Replace the extra focus its Outside-cycle gap allows (US-110).
    SetExtraFocus { gap_id: String, minutes: i64 },
}

/// What History asks of the engine's owner. `seq` comes back on the reply, so an answer to an
/// older question is never drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HistoryRequest {
    /// The week holding `day` (`YYYY-MM-DD`) and that day's detail.
    Load {
        seq: u64,
        day: String,
    },
    Edit {
        seq: u64,
        edit: HistoryEdit,
    },
}

/// The owner's answer to one [`HistoryRequest`], delivered through [`receive`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HistoryReply {
    Week {
        seq: u64,
        result: Result<Box<HistoryWeek>, String>,
    },
    Edited {
        seq: u64,
        result: Result<(), String>,
    },
}

/// What [`execute`] hands back to the owner: the reply for the window, and for an edit that
/// worked, the outcome to publish (its snapshot) and whose alerts to deliver, like any command.
#[derive(Debug)]
pub struct Answer {
    pub reply: HistoryReply,
    pub outcome: Option<Outcome>,
}

/// Runs one request on the engine at `now`. Only the engine's owner calls this, inside its
/// single apply funnel. A load writes nothing.
pub fn execute(engine: &mut Engine, now: i64, request: HistoryRequest) -> Answer {
    match request {
        HistoryRequest::Load { seq, day } => Answer {
            reply: HistoryReply::Week {
                seq,
                result: commands::history_query(engine, now, HistoryArgs { day })
                    .map(Box::new)
                    .map_err(|e| e.to_string()),
            },
            outcome: None,
        },
        HistoryRequest::Edit { seq, edit } => {
            let ran = match edit {
                HistoryEdit::LinkSession {
                    session_id,
                    task_id,
                } => commands::link_session(
                    engine,
                    now,
                    LinkSessionArgs {
                        session_id,
                        task_id,
                    },
                ),
                HistoryEdit::SetCategory {
                    session_id,
                    category,
                } => commands::set_session_category(
                    engine,
                    now,
                    SessionCategoryArgs {
                        session_id,
                        category,
                    },
                ),
                HistoryEdit::SetExtraFocus { gap_id, minutes } => {
                    commands::set_extra_focus(engine, now, ExtraFocusArgs { gap_id, minutes })
                }
            };
            match ran {
                Ok(outcome) => Answer {
                    reply: HistoryReply::Edited {
                        seq,
                        result: Ok(()),
                    },
                    outcome: Some(outcome),
                },
                Err(e) => Answer {
                    reply: HistoryReply::Edited {
                        seq,
                        result: Err(e.to_string()),
                    },
                    outcome: None,
                },
            }
        }
    }
}

/// What History needs from the app state that holds it. The root implements it for `AppState`.
pub trait Host: 'static {
    /// The engine's latest snapshot.
    fn snapshot(&self) -> &Snapshot;
    /// Now on the engine's clock, in epoch ms: which day is today.
    fn now_ms(&self) -> i64;
    fn history(&self) -> &HistoryState;
    fn history_mut(&mut self) -> &mut HistoryState;
    /// Hands a request to the engine's owner. Its reply comes back through [`receive`].
    fn send(&mut self, request: HistoryRequest);
    /// When sync last brought this profile's data up to date, if it has: a sync can change
    /// finished work the snapshot's own fields don't show (main's `sync?.lastSyncedAt`).
    fn synced_at(&self) -> Option<i64> {
        None
    }
}

/// The question the shown data answers: this profile, this day, after this change.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Want {
    profile: String,
    day: String,
    revision: String,
    reload: u64,
}

/// The edit dialog for one finished focus. Its drafts live on [`HistoryState`] so the fields'
/// lenses always find them.
struct EditState {
    entry_id: String,
    /// The entry values the drafts started from, so a change that arrives from elsewhere moves
    /// untouched drafts with it.
    base: (String, i64),
    /// What this dialog just saved, so its own refresh never overwrites what is typed next.
    saved: Option<(String, i64)>,
    /// A refusal, shown while both drafts still hold the text it was about.
    error: Option<FieldError>,
    /// The edit in flight; every control waits for it.
    busy: Option<Busy>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FieldError {
    category: String,
    minutes: String,
    message: String,
}

struct Busy {
    seq: u64,
    sent: Option<(String, i64)>,
}

/// What a person is looking at on History. Never a copy of the engine's data beyond the last
/// week it read, which is drawn only for the profile it came from.
pub struct HistoryState {
    /// The picked day; `None` follows today.
    day: Option<String>,
    shown_profile: Option<String>,
    loaded: Option<Box<HistoryWeek>>,
    error: Option<String>,
    next_seq: u64,
    /// The load in flight.
    load_seq: Option<u64>,
    asked: Option<Want>,
    /// Weeks that came back for another profile or day than asked, in a row.
    strays: u8,
    reload: u64,
    /// Another surface replaced History; nothing is read until it polls again.
    hidden: bool,
    /// When the day became unknown on screen (seconds on the window clock), while it still is.
    pending_since: Option<f64>,
    slow: bool,
    edit: Option<EditState>,
    category_draft: TextEdit,
    minutes_draft: TextEdit,
    task_menu: SelectState,
}

impl Default for HistoryState {
    fn default() -> Self {
        HistoryState {
            day: None,
            shown_profile: None,
            loaded: None,
            error: None,
            next_seq: 0,
            load_seq: None,
            asked: None,
            strays: 0,
            reload: 0,
            hidden: false,
            pending_since: None,
            slow: false,
            edit: None,
            category_draft: TextEdit::new(""),
            minutes_draft: TextEdit::new(""),
            task_menu: SelectState::new(),
        }
    }
}

impl std::fmt::Debug for HistoryState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HistoryState")
            .field("day", &self.day)
            .field("loaded", &self.loaded.as_ref().map(|w| &w.selected.day))
            .field("error", &self.error)
            .field("load_seq", &self.load_seq)
            .field("slow", &self.slow)
            .field("editing", &self.edit.as_ref().map(|e| &e.entry_id))
            .finish_non_exhaustive()
    }
}

impl HistoryState {
    fn seq(&mut self) -> u64 {
        self.next_seq += 1;
        self.next_seq
    }

    /// The week to draw: only data read from the profile open now, for the day picked now.
    fn showing(&self, profile: &str, selected: &str) -> Option<&HistoryWeek> {
        self.loaded
            .as_deref()
            .filter(|w| w.profile == profile && w.selected.day == selected)
    }

    /// The loaded week when it is the open profile's, whatever day it was for (the strip keeps
    /// a week's totals while another day of it loads).
    fn week(&self, profile: &str) -> Option<&HistoryWeek> {
        self.loaded.as_deref().filter(|w| w.profile == profile)
    }

    /// A read or an edit is out with the engine's owner and its answer hasn't landed.
    pub fn is_waiting(&self) -> bool {
        self.load_seq.is_some() || self.edit.as_ref().is_some_and(|e| e.busy.is_some())
    }

    /// The day the loading art is for has been unknown for a while.
    pub fn is_slow(&self) -> bool {
        self.slow
    }

    /// The picked day, `YYYY-MM-DD`, or None while following today.
    pub fn picked_day(&self) -> Option<&str> {
        self.day.as_deref()
    }

    /// Shows `day` (`YYYY-MM-DD`) the next time History polls, as picking it in the strip does.
    pub fn pick_day(&mut self, day: impl Into<String>) {
        self.day = Some(day.into());
    }
}

/// The day on screen: the picked one, else today on the engine's clock.
fn selected<S: Host>(s: &S) -> String {
    s.history()
        .day
        .clone()
        .unwrap_or_else(|| local_day(s.now_ms()))
}

/// What changes when finished work may have changed (main's `revision`).
fn revision(s: &Snapshot, synced_at: Option<i64>) -> String {
    [
        s.phase.to_owned(),
        s.session_id.clone().unwrap_or_default(),
        s.today.focus_ms.to_string(),
        s.today.pomodoros.to_string(),
        s.gap_edit
            .as_ref()
            .map(|g| g.extra_min.to_string())
            .unwrap_or_default(),
        s.water.drinks_today.to_string(),
        s.water.last_drink_id.clone().unwrap_or_default(),
        synced_at.map(|t| t.to_string()).unwrap_or_default(),
    ]
    .join("|")
}

/// Brings History in line with the snapshot and the picked day: drops another profile's data,
/// asks for the shown day when it, the profile or finished work changed, and shows the loading
/// art once a day has been unknown for [`LOADING_DELAY_S`]. The root calls it from `poll` while
/// History is the shown surface; History's own controls call it too. True when it changed what
/// the window draws.
pub fn poll<S: Host>(s: &mut S, tx: &mut Tx) -> bool {
    let mut changed = false;
    s.history_mut().hidden = false;
    let profile = s.snapshot().profile.clone();
    if s.history().shown_profile.as_deref() != Some(profile.as_str()) {
        let h = s.history_mut();
        if h.shown_profile.replace(profile.clone()).is_some() {
            h.day = None;
            h.loaded = None;
            h.error = None;
            h.edit = None;
            changed = true;
        }
    }
    let want = Want {
        profile: profile.clone(),
        day: selected(s),
        revision: revision(s.snapshot(), s.synced_at()),
        reload: s.history().reload,
    };
    if s.history().asked.as_ref() != Some(&want) {
        let day = want.day.clone();
        let h = s.history_mut();
        if h.asked
            .as_ref()
            .is_some_and(|a| a.profile != want.profile || a.day != want.day)
        {
            h.error = None;
            h.strays = 0;
        }
        let seq = h.seq();
        h.load_seq = Some(seq);
        h.asked = Some(want);
        s.send(HistoryRequest::Load { seq, day });
        changed = true;
    }
    let day = selected(s);
    let h = s.history_mut();
    let pending = h.showing(&profile, &day).is_none() && h.error.is_none();
    let now = tx.clock();
    match (pending, h.pending_since) {
        (true, None) => {
            h.pending_since = Some(now);
            tx.wake_at_key(SLOW_WAKE, now + LOADING_DELAY_S);
        }
        (false, Some(_)) => {
            h.pending_since = None;
        }
        _ => {}
    }
    let slow = h
        .pending_since
        .is_some_and(|since| now - since >= LOADING_DELAY_S - 1e-6);
    if slow != h.slow {
        h.slow = slow;
        changed = true;
    }
    if let Some(since) = h.pending_since.filter(|_| !slow) {
        tx.wake_at_key(SLOW_WAKE, since + LOADING_DELAY_S);
    }
    changed
}

/// Takes the engine owner's answer. A week for an older question, or from another profile, is
/// never drawn. True when the window needs to draw it.
pub fn receive<S: Host>(s: &mut S, reply: HistoryReply, tx: &mut Tx) -> bool {
    let changed = match reply {
        HistoryReply::Week { seq, result } => {
            let h = s.history_mut();
            if h.load_seq != Some(seq) {
                return false;
            }
            h.load_seq = None;
            match result {
                Ok(week)
                    if h.asked.as_ref().is_some_and(|a| {
                        a.profile != week.profile || a.day != week.selected.day
                    }) =>
                {
                    h.strays += 1;
                    if h.strays < STRAY_LIMIT {
                        h.asked = None;
                    } else {
                        h.error = Some("The open profile changed while it loaded.".into());
                    }
                }
                Ok(week) => {
                    h.strays = 0;
                    h.loaded = Some(week);
                    h.error = None;
                }
                Err(message) => h.error = Some(message),
            }
            edit::follow(s);
            true
        }
        HistoryReply::Edited { seq, result } => {
            let h = s.history_mut();
            let mut changed = false;
            if let Some(e) = h.edit.as_mut()
                && e.busy.as_ref().is_some_and(|b| b.seq == seq)
            {
                let sent = e.busy.take().and_then(|b| b.sent);
                match result {
                    Ok(()) => {
                        e.error = None;
                        if sent.is_some() {
                            e.saved = sent;
                        }
                    }
                    Err(message) => {
                        e.error = Some(FieldError {
                            category: h.category_draft.text.clone(),
                            minutes: h.minutes_draft.text.clone(),
                            message,
                        })
                    }
                }
                changed = true;
            }
            h.reload += 1;
            changed
        }
    };
    if s.history().hidden {
        return changed;
    }
    poll(s, tx) || changed
}

/// The root calls this when another surface replaces History: the edit dialog never outlives
/// the surface it edits, and the next showing reads the day again.
pub fn hide(state: &mut HistoryState) {
    state.hidden = true;
    state.edit = None;
    state.load_seq = None;
    state.asked = None;
    state.pending_since = None;
    state.slow = false;
}

fn pick_day<S: Host>(s: &mut S, day: String, tx: &mut Tx) {
    s.history_mut().day = Some(day);
    poll(s, tx);
}

fn entry<'a>(week: &'a HistoryWeek, id: &str) -> Option<&'a HistoryEntry> {
    week.selected
        .entries
        .iter()
        .find(|x| x.kind == "focus" && x.id == id)
}

/// The History screen: `fn(&AppState, &mut Cx<AppState>) -> El` once `AppState: Host`.
pub fn view<S: Host>(s: &S, cx: &mut Cx<S>) -> El {
    let ui = Ui::install(cx);
    let mut layer = Vec::new();
    let body = page::page(s, &ui);
    edit::dialog(s, &ui, &mut layer);
    with_layer(body, layer)
}
