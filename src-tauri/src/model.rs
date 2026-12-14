use serde::{Deserialize, Serialize};

pub const FOCUS_MS: i64 = 25 * 60 * 1000;
pub const BREAK_MS: i64 = 5 * 60 * 1000;
pub const REMIND_AFTER_MS: i64 = 5 * 60 * 1000;
pub const GAP_THRESHOLD_MS: i64 = 60 * 1000;
pub const HEARTBEAT_EVERY_MS: i64 = 15 * 1000;
pub const TITLE_MAX: usize = 120;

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
}

impl Alert {
    pub fn key(&self) -> &str {
        match self {
            Alert::FocusDone { key, .. } | Alert::Reminder { key } | Alert::BreakOver { key } => {
                key
            }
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

/// What the renderer draws. It never advances the timer itself (TRD §3.2).
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub phase: &'static str,
    pub now_ms: i64,
    pub session_id: Option<String>,
    pub task_id: Option<String>,
    pub task_title: Option<String>,
    pub paused: bool,
    /// Focus deadline while running; `None` while paused.
    pub deadline_ms: Option<i64>,
    pub remaining_ms: Option<i64>,
    pub gap_start_ms: Option<i64>,
    pub badge: bool,
    pub break_deadline_ms: Option<i64>,
    pub away_ms: Option<i64>,
    pub gap_edit: Option<GapEdit>,
    pub today: DayStats,
    pub tasks: Vec<TaskView>,
}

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
