use serde::{Deserialize, Serialize};

pub const FOCUS_MS: i64 = 25 * 60 * 1000;
pub const BREAK_MS: i64 = 5 * 60 * 1000;
pub const REMIND_AFTER_MS: i64 = 5 * 60 * 1000;
pub const GAP_THRESHOLD_MS: i64 = 60 * 1000;
pub const HEARTBEAT_EVERY_MS: i64 = 15 * 1000;
pub const TITLE_MAX: usize = 120;
pub const CATEGORY_MAX: usize = 40;
pub const DEFAULT_CATEGORY: &str = "General";

/// The one representable timer state (TRD §3.1). Persisted as JSON in `runtime`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Phase {
    Idle,
    #[serde(rename_all = "camelCase")]
    Focus {
        session_id: String,
        task_id: Option<String>,
        started_at: i64,
        paused_ms: i64,
        paused_since: Option<i64>,
        /// Start of the open counted segment; `None` while paused.
        seg_start: Option<i64>,
    },
    #[serde(rename_all = "camelCase")]
    FocusOver {
        session_id: String,
        gap_id: String,
        gap_start: i64,
    },
    #[serde(rename_all = "camelCase")]
    Break {
        break_id: String,
        after_session_id: Option<String>,
        started_at: i64,
        deadline: i64,
    },
    #[serde(rename_all = "camelCase")]
    BreakOver {
        break_id: String,
    },
    #[serde(rename_all = "camelCase")]
    GapPending {
        session_id: String,
        task_id: Option<String>,
        started_at: i64,
        paused_ms: i64,
        deadline: i64,
        gap_start: i64,
        gap_end: i64,
    },
}

impl Phase {
    pub fn name(&self) -> &'static str {
        match self {
            Phase::Idle => "idle",
            Phase::Focus { .. } => "focus",
            Phase::FocusOver { .. } => "focusOver",
            Phase::Break { .. } => "break",
            Phase::BreakOver { .. } => "breakOver",
            Phase::GapPending { .. } => "gapPending",
        }
    }
}

/// An OS notification the engine decided to send. Its at-most-once key is already stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Alert {
    FocusDone {
        key: String,
        task_title: Option<String>,
    },
    Reminder {
        key: String,
    },
    BreakOver {
        key: String,
    },
    /// A new focus run began (never on resume, a to-do switch or a category change).
    FocusStarted {
        key: String,
    },
    /// A break was started by hand. `water` is true when that break also raised a water card,
    /// so both go out as one alert.
    BreakStarted {
        key: String,
        water: bool,
    },
    /// A timed water reminder came due.
    WaterDue {
        key: String,
    },
}

impl Alert {
    pub fn key(&self) -> &str {
        match self {
            Alert::FocusDone { key, .. }
            | Alert::Reminder { key }
            | Alert::BreakOver { key }
            | Alert::FocusStarted { key }
            | Alert::BreakStarted { key, .. }
            | Alert::WaterDue { key } => key,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GapAnswer {
    Keep,
    Discard,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TaskView {
    pub id: String,
    pub title: String,
    pub estimate: Option<i64>,
    pub done_at: Option<i64>,
    pub created_at: i64,
    pub pomodoros: i64,
    pub focus_ms: i64,
    pub partial_ms: i64,
    /// When Start fresh archived it; None while it is in Today.
    pub archived_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GapEdit {
    pub gap_id: String,
    pub max_minutes: i64,
    pub extra_min: i64,
    pub task_title: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DayStats {
    pub pomodoros: i64,
    pub focus_ms: i64,
    pub partial_ms: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HistoryDay {
    pub day: String,
    pub focus_ms: i64,
}

/// One finished focus session or break, with the time it counts toward one local day.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub id: String,
    /// `focus` or `break`.
    pub kind: &'static str,
    pub start_ms: i64,
    pub end_ms: i64,
    /// Counted time on this day: segments clipped to the day, plus extra focus on its gap day.
    pub counted_ms: i64,
    pub category: String,
    /// `completed` or `partial` for a focus; `None` for a break.
    pub outcome: Option<&'static str>,
    /// The to-do the session's credit and minutes belong to (US-120).
    pub task_id: Option<String>,
    pub task_title: Option<String>,
    pub extra_min: i64,
    /// The session's Outside-cycle gap when it starts on this day (US-110).
    pub gap_id: Option<String>,
    /// Whole minutes that gap allows, once it has ended; `None` while it is still open.
    pub max_extra_min: Option<i64>,
    pub this_device: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CategoryTotal {
    pub name: String,
    /// `focus` or `break`.
    pub kind: &'static str,
    pub ms: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DayHistory {
    pub day: String,
    pub focus_ms: i64,
    pub break_ms: i64,
    pub partial_ms: i64,
    pub pomodoros: i64,
    /// Distinct to-dos marked done on this local day, including ones deleted later.
    pub tasks_completed: i64,
    /// Drinks logged on this local day; never reminder records, skipped nudges or volume.
    pub drinks_logged: i64,
    /// Focus categories with time, largest first, then the Break row.
    pub categories: Vec<CategoryTotal>,
    pub entries: Vec<HistoryEntry>,
}

/// History for the Mon–Sun week holding the selected day (US-119).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HistoryWeek {
    /// The profile the data was read from (same value as \`Snapshot::profile\`).
    pub profile: String,
    pub week_start: String,
    pub today: String,
    pub days: Vec<HistoryDay>,
    pub selected: DayHistory,
}

/// What the renderer draws. It never advances the timer itself (TRD §3.2).
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    /// The open profile's folder name; History data is shown only for the same profile.
    pub profile: String,
    pub phase: &'static str,
    pub now_ms: i64,
    pub session_id: Option<String>,
    pub task_id: Option<String>,
    pub task_title: Option<String>,
    pub paused: bool,
    /// Focus deadline while running; `None` while paused.
    pub deadline_ms: Option<i64>,
    pub remaining_ms: Option<i64>,
    /// FocusOver only: start of the Outside-cycle gap, which is the focus deadline (the actual
    /// finish time when the 25:00 countdown completed).
    pub gap_start_ms: Option<i64>,
    pub badge: bool,
    pub break_deadline_ms: Option<i64>,
    pub away_ms: Option<i64>,
    pub gap_edit: Option<GapEdit>,
    /// Categories already used in this profile, most used first (P15 suggestions).
    pub categories: Vec<String>,
    /// Category of the session the timer is on (focus, away or Outside cycle); `None` otherwise.
    pub session_category: Option<String>,
    pub today: DayStats,
    /// Today's to-dos; archived ones are left out.
    pub tasks: Vec<TaskView>,
    /// To-dos from before today that Start fresh would archive now (NAU-353).
    pub older_task_ids: Vec<String>,
    /// Archived to-dos, most recently archived first, with their kept effort.
    pub archived: Vec<TaskView>,
    pub water: crate::water::WaterView,
    /// The illustrated landscape Scene draws behind the timer (NAU-386). A view preference of
    /// this profile only: choosing one never touches the timer, to-dos or sessions.
    pub scenery: &'static str,
}

/// Landscapes Scene can draw, the first one being the default.
pub const SCENERIES: [&str; 3] = ["hills", "coast", "pines"];

#[derive(Debug, thiserror::Error, Serialize, PartialEq, Eq)]
#[serde(tag = "code", content = "message", rename_all = "camelCase")]
pub enum CommandError {
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    NotAllowed(String),
    #[error("{0}")]
    NotFound(String),
    #[error("storage error: {0}")]
    Storage(String),
}

impl From<rusqlite::Error> for CommandError {
    fn from(e: rusqlite::Error) -> Self {
        CommandError::Storage(e.to_string())
    }
}

impl From<serde_json::Error> for CommandError {
    fn from(e: serde_json::Error) -> Self {
        CommandError::Storage(e.to_string())
    }
}

pub type CmdResult<T> = Result<T, CommandError>;
