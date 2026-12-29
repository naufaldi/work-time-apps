use chrono::{Local, LocalResult, NaiveTime, TimeZone};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use uuid::Uuid;

use crate::db;
use crate::model::*;
use crate::water::{DrinkInput, Serving, WaterKind, WaterSettings};

/// The single owner of the timer phase. Every input runs `reconcile` first (TRD §3.1),
/// except `resolve_gap`, and every state change commits in one transaction.
pub struct Engine {
    pub(crate) activity: crate::activity::Tracker,
    conn: Connection,
    device_id: String,
    /// Last moment the process is known to have been alive and ticking.
    last_alive: Option<i64>,
    last_heartbeat_write: i64,
    /// Name of the profile folder this database lives in, so the renderer can match data to
    /// the open profile. In-memory and preview databases are "local".
    profile: String,
}

fn new_id() -> String {
    Uuid::now_v7().to_string()
}

fn task_gone() -> CommandError {
    CommandError::NotFound("That to-do no longer exists.".into())
}

fn focus_gone() -> CommandError {
    CommandError::NotFound("That focus no longer exists.".into())
}

pub fn local_day(ms: i64) -> String {
    match Local.timestamp_millis_opt(ms) {
        LocalResult::Single(t) | LocalResult::Ambiguous(t, _) => t.format("%Y-%m-%d").to_string(),
        LocalResult::None => String::from("1970-01-01"),
    }
}

pub(crate) fn local_midnight_bounds(now: i64) -> (i64, i64) {
    let today = match Local.timestamp_millis_opt(now) {
        LocalResult::Single(t) | LocalResult::Ambiguous(t, _) => t.date_naive(),
        LocalResult::None => return (now, now),
    };
    let start = Local
        .from_local_datetime(&today.and_time(NaiveTime::MIN))
        .earliest()
        .map(|t| t.timestamp_millis())
        .unwrap_or(now);
    let next = today.succ_opt().unwrap_or(today);
    let end = Local
        .from_local_datetime(&next.and_time(NaiveTime::MIN))
        .earliest()
        .map(|t| t.timestamp_millis())
        .unwrap_or(now);
    (start, end)
}

fn focus_deadline(started_at: i64, paused_ms: i64) -> i64 {
    started_at + FOCUS_MS + paused_ms
}

fn trimmed_text(text: &str, max: usize, empty: &str, too_long: &str) -> CmdResult<String> {
    let t = text.trim();
    if t.is_empty() {
        return Err(CommandError::Invalid(empty.into()));
    }
    if t.chars().count() > max {
        return Err(CommandError::Invalid(format!(
            "{too_long} {max} characters."
        )));
    }
    Ok(t.to_string())
}

pub fn validate_title(title: &str) -> CmdResult<String> {
    trimmed_text(
        title,
        TITLE_MAX,
        "Give the to-do a title.",
        "Keep the title under",
    )
}

pub fn validate_estimate(estimate: Option<i64>) -> CmdResult<Option<i64>> {
    match estimate {
        Some(e) if !(1..=4).contains(&e) => Err(CommandError::Invalid(
            "Estimate is 1 to 4 Pomodoros.".into(),
        )),
        other => Ok(other),
    }
}

/// A session category (P15): a short free-text name, never empty.
pub fn validate_category(category: &str) -> CmdResult<String> {
    let c = trimmed_text(
        category,
        CATEGORY_MAX,
        "Give the category a name.",
        "Keep the category under",
    )?;
    if c.chars().any(char::is_control) {
        return Err(CommandError::Invalid(
            "A category can't contain line breaks or other control characters.".into(),
        ));
    }
    Ok(c)
}

impl Engine {
    pub fn open(path: &std::path::Path, now: i64) -> CmdResult<Self> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        let dir = path.parent();
        let profiles = dir
            .and_then(|d| d.parent())
            .filter(|d| d.file_name().is_some_and(|n| n == "profiles"));
        let install = profiles
            .and_then(|p| p.parent())
            .map(|b| b.join("device-id"));
        let mut engine = Self::with_connection(conn, now, install.as_deref())?;
        if let Some(name) = dir
            .and_then(|d| d.file_name())
            .filter(|_| profiles.is_some())
        {
            engine.profile = name.to_string_lossy().into_owned();
        }
        Ok(engine)
    }

    pub fn open_in_memory(now: i64) -> CmdResult<Self> {
        Self::with_connection(Connection::open_in_memory()?, now, None)
    }

    /// `install` is the per-install device id file (TRD §3.3: one device id per install), so
    /// every profile on this computer, and a profile recreated after "Delete this computer's
    /// copy", labels this computer's sessions the same way.
    fn with_connection(
        mut conn: Connection,
        now: i64,
        install: Option<&std::path::Path>,
    ) -> CmdResult<Self> {
        db::migrate(&mut conn)?;
        // When this profile was first opened here: the sync service uses it to refuse work
        // older than the account's last deletion (US-131).
        conn.execute(
            "INSERT OR IGNORE INTO meta (key, value) VALUES ('created_at', ?1)",
            [now.to_string()],
        )?;
        let device_id = db::meta(&conn, "device_id")?;
        let installed = install
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let device_id = match device_id {
            Some(d) => d,
            None => {
                let d = installed.clone().unwrap_or_else(new_id);
                db::put_meta(&conn, "device_id", &d)?;
                d
            }
        };
        if let (Some(p), None) = (install, &installed) {
            std::fs::write(p, &device_id).map_err(|e| CommandError::Storage(e.to_string()))?;
        }
        conn.execute(
            "INSERT OR IGNORE INTO runtime (id, phase_json, heartbeat_at) VALUES (1, ?1, ?2)",
            params![serde_json::to_string(&Phase::Idle)?, now],
        )?;
        let heartbeat: Option<i64> =
            conn.query_row("SELECT heartbeat_at FROM runtime WHERE id = 1", [], |r| {
                r.get(0)
            })?;
        Ok(Self {
            activity: Default::default(),
            conn,
            device_id,
            last_alive: heartbeat,
            last_heartbeat_write: heartbeat.unwrap_or(now),
            profile: String::from("local"),
        })
    }

    pub(crate) fn conn(&self) -> &Connection {
        &self.conn
    }

    pub(crate) fn device_id(&self) -> &str {
        &self.device_id
    }

    pub fn profile(&self) -> &str {
        &self.profile
    }

    pub fn phase(&self) -> CmdResult<Phase> {
        let json: String =
            self.conn
                .query_row("SELECT phase_json FROM runtime WHERE id = 1", [], |r| {
                    r.get(0)
                })?;
        Ok(serde_json::from_str(&json)?)
    }

    fn write_phase(tx: &Transaction<'_>, phase: &Phase, now: i64) -> CmdResult<()> {
        tx.execute(
            "UPDATE runtime SET phase_json = ?1, heartbeat_at = ?2 WHERE id = 1",
            params![serde_json::to_string(phase)?, now],
        )?;
        Ok(())
    }

    /// Inserts an at-most-once notification key. Returns true only the first time.
    fn claim_alert(tx: &Transaction<'_>, key: &str, now: i64, result: &str) -> CmdResult<bool> {
        let n = tx.execute(
            "INSERT OR IGNORE INTO notifications (key, attempted_at, result) VALUES (?1, ?2, ?3)",
            params![key, now, result],
        )?;
        Ok(n == 1)
    }

    pub fn record_alert_result(&self, key: &str, result: &str) -> CmdResult<()> {
        self.conn.execute(
            "UPDATE notifications SET result = ?2 WHERE key = ?1",
            params![key, result],
        )?;
        Ok(())
    }

    /// A to-do that still exists (not deleted): its title and whether it is archived.
    fn live_task(&self, task_id: &str) -> CmdResult<Option<(String, bool)>> {
        Ok(self
            .conn
            .query_row(
                "SELECT title, archived_at IS NOT NULL FROM tasks WHERE id = ?1 AND deleted = 0",
                [task_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }

    /// A deleted task's time reads as untitled (US-128), so it has no title.
    fn task_title(&self, task_id: Option<&str>) -> CmdResult<Option<String>> {
        let Some(id) = task_id else { return Ok(None) };
        Ok(self.live_task(id)?.map(|(title, _)| title))
    }

    fn close_gap(tx: &Transaction<'_>, gap_id: &str, now: i64) -> CmdResult<()> {
        tx.execute(
            "UPDATE gaps SET end = ?2 WHERE id = ?1 AND end IS NULL",
            params![gap_id, now],
        )?;
        Ok(())
    }

    fn insert_segment(
        tx: &Transaction<'_>,
        session_id: &str,
        task_id: Option<&str>,
        start: i64,
        end: i64,
    ) -> CmdResult<()> {
        if end > start {
            tx.execute(
                "INSERT INTO segments (session_id, task_id, start, end) VALUES (?1, ?2, ?3, ?4)",
                params![session_id, task_id, start, end],
            )?;
        }
        Ok(())
    }

    /// The scheduler's 1 Hz input. Records liveness, runs reconcile and the timed water check.
    pub fn tick(&mut self, now: i64) -> CmdResult<Vec<Alert>> {
        let mut alerts = self.reconcile(now, false)?;
        let phase = self.phase()?;
        if let Some(nudge_id) =
            crate::water::tick_timed(&mut self.conn, Self::current_break(&phase), now)?
        {
            let key = format!("water:{nudge_id}");
            let tx = self.conn.transaction()?;
            if Self::claim_alert(&tx, &key, now, "pending")? {
                alerts.push(Alert::WaterDue { key });
            }
            tx.commit()?;
        }
        self.mark_alive(now)?;
        self.activity.tick(now);
        Ok(alerts)
    }

    /// First reconcile after the process starts: overdue breaks end silently (US-111, US-115).
    pub fn launch(&mut self, now: i64) -> CmdResult<Vec<Alert>> {
        let alerts = self.reconcile(now, true)?;
        self.mark_alive(now)?;
        Ok(alerts)
    }

    fn mark_alive(&mut self, now: i64) -> CmdResult<()> {
        self.last_alive = Some(now);
        if now - self.last_heartbeat_write >= HEARTBEAT_EVERY_MS || now < self.last_heartbeat_write
        {
            self.conn
                .execute("UPDATE runtime SET heartbeat_at = ?1 WHERE id = 1", [now])?;
            self.last_heartbeat_write = now;
        }
        Ok(())
    }

    /// TRD §3.1: gap check first, then due events.
    fn reconcile(&mut self, now: i64, at_launch: bool) -> CmdResult<Vec<Alert>> {
        let mut alerts = Vec::new();
        let phase = self.phase()?;

        if let Phase::Focus {
            session_id,
            task_id,
            started_at,
            paused_ms,
            paused_since: None,
            seg_start: Some(seg_start),
        } = &phase
        {
            let alive = self.last_alive.unwrap_or(now).max(*seg_start);
            let deadline = focus_deadline(*started_at, *paused_ms);
            if now - alive > GAP_THRESHOLD_MS && alive < deadline {
                let tx = self.conn.transaction()?;
                Self::insert_segment(&tx, session_id, task_id.as_deref(), *seg_start, alive)?;
                let next = Phase::GapPending {
                    session_id: session_id.clone(),
                    task_id: task_id.clone(),
                    started_at: *started_at,
                    paused_ms: *paused_ms,
                    deadline,
                    gap_start: alive,
                    gap_end: now,
                };
                Self::write_phase(&tx, &next, now)?;
                tx.commit()?;
                return Ok(alerts);
            }
        }

        match phase {
            Phase::Focus {
                session_id,
                task_id,
                started_at,
                paused_ms,
                paused_since: None,
                seg_start,
            } => {
                let deadline = focus_deadline(started_at, paused_ms);
                if deadline <= now {
                    let title = self.task_title(task_id.as_deref())?;
                    let tx = self.conn.transaction()?;
                    if let Some(s) = seg_start {
                        Self::insert_segment(&tx, &session_id, task_id.as_deref(), s, deadline)?;
                    }
                    if Self::complete_focus(&tx, &session_id, deadline, now)? {
                        let key = format!("focus-done:{session_id}");
                        if Self::claim_alert(&tx, &key, now, "pending")? {
                            alerts.push(Alert::FocusDone {
                                key,
                                task_title: title,
                            });
                        }
                    }
                    tx.commit()?;
                }
            }
            Phase::Break {
                break_id, deadline, ..
            } if deadline <= now => {
                let tx = self.conn.transaction()?;
                tx.execute(
                    "UPDATE breaks SET ended_at = ?2 WHERE id = ?1 AND ended_at IS NULL",
                    params![break_id, deadline],
                )?;
                let key = format!("break-over:{break_id}");
                let result = if at_launch { "suppressed" } else { "pending" };
                if Self::claim_alert(&tx, &key, now, result)? && !at_launch {
                    alerts.push(Alert::BreakOver { key });
                }
                Self::write_phase(&tx, &Phase::BreakOver { break_id }, now)?;
                tx.commit()?;
            }
            _ => {}
        }

        if let Phase::FocusOver {
            session_id,
            gap_start,
            ..
        } = self.phase()?
        {
            if now >= gap_start + REMIND_AFTER_MS {
                let key = format!("remind:{session_id}");
                let tx = self.conn.transaction()?;
                if Self::claim_alert(&tx, &key, now, "pending")? {
                    alerts.push(Alert::Reminder { key });
                }
                tx.commit()?;
            }
        }
        Ok(alerts)
    }

    /// The only code that credits a Pomodoro (TRD §4.2). Guarded so it can change one row once.
    /// Writes the FocusOver phase and opens the gap at the deadline.
    fn complete_focus(
        tx: &Transaction<'_>,
        session_id: &str,
        deadline: i64,
        now: i64,
    ) -> CmdResult<bool> {
        let changed = tx.execute(
            "UPDATE sessions SET outcome = 'completed', credited_at = ?2, credit_day = ?3, ended_at = ?2
             WHERE id = ?1 AND outcome = 'running' AND credited_at IS NULL",
            params![session_id, deadline, local_day(deadline)],
        )?;
        if changed == 0 {
            return Ok(false);
        }
        let gap_id = new_id();
        tx.execute(
            "INSERT INTO gaps (id, session_id, start) VALUES (?1, ?2, ?3)",
            params![gap_id, session_id, deadline],
        )?;
        Self::write_phase(
            tx,
            &Phase::FocusOver {
                session_id: session_id.to_string(),
                gap_id,
                gap_start: deadline,
            },
            now,
        )?;
        Ok(true)
    }

    fn task_exists(&self, task_id: &str) -> CmdResult<bool> {
        Ok(self.live_task(task_id)?.is_some())
    }

    /// A focus can start on, or switch to, a to-do that exists and isn't archived (NAU-353). A
    /// list shown before an archive may still send its id. The current session's own to-do
    /// stays startable even when another computer archived it meanwhile.
    fn ensure_startable(&self, task_id: &str) -> CmdResult<()> {
        match self.live_task(task_id)? {
            None => Err(task_gone()),
            Some((_, true)) if self.session_task()?.as_deref() != Some(task_id) => {
                Err(CommandError::NotAllowed(
                    "That to-do is archived. Restore it to focus on it.".into(),
                ))
            }
            Some(_) => Ok(()),
        }
    }

    pub fn start_focus(&mut self, now: i64, task_id: Option<String>) -> CmdResult<Vec<Alert>> {
        self.start_focus_in(now, task_id, None)
    }

    /// `start_focus` with the category the new session is tagged with (P15). A focus that is
    /// already running keeps its own session and takes the category, if one was given.
    pub fn start_focus_in(
        &mut self,
        now: i64,
        task_id: Option<String>,
        category: Option<String>,
    ) -> CmdResult<Vec<Alert>> {
        let category = category.as_deref().map(validate_category).transpose()?;
        if let Some(t) = &task_id {
            self.ensure_startable(t)?;
        }
        let mut alerts = self.reconcile(now, false)?;
        match self.phase()? {
            Phase::Idle | Phase::BreakOver { .. } => {
                alerts.extend(self.begin_session(now, task_id, category)?)
            }
            Phase::FocusOver { gap_id, .. } => {
                let tx = self.conn.transaction()?;
                Self::close_gap(&tx, &gap_id, now)?;
                tx.commit()?;
                alerts.extend(self.begin_session(now, task_id, category)?);
            }
            Phase::Focus {
                session_id,
                task_id: current,
                ..
            } => {
                if let Some(t) = task_id {
                    if current.as_deref() != Some(t.as_str()) {
                        self.link_run(now, t)?;
                    }
                }
                if let Some(c) = category {
                    self.set_session_category(&session_id, &c)?;
                }
            }
            Phase::Break { .. } => {
                return Err(CommandError::NotAllowed(
                    "The break runs its full 5 minutes. Start focus when it ends.".into(),
                ))
            }
            Phase::GapPending { .. } => {
                return Err(CommandError::NotAllowed(
                    "Answer the keep or discard question first.".into(),
                ))
            }
        }
        Ok(alerts)
    }

    /// Opens a new focus run and claims its one "Focus started" alert in the same transaction.
    fn begin_session(
        &mut self,
        now: i64,
        task_id: Option<String>,
        category: Option<String>,
    ) -> CmdResult<Option<Alert>> {
        let session_id = new_id();
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO sessions (id, device_id, category, started_at, outcome)
             VALUES (?1, ?2, COALESCE(?3, ?4), ?5, 'running')",
            params![session_id, self.device_id, category, DEFAULT_CATEGORY, now],
        )?;
        let key = format!("focus-start:{session_id}");
        let alert =
            Self::claim_alert(&tx, &key, now, "pending")?.then_some(Alert::FocusStarted { key });
        Self::write_phase(
            &tx,
            &Phase::Focus {
                session_id,
                task_id,
                started_at: now,
                paused_ms: 0,
                paused_since: None,
                seg_start: Some(now),
            },
            now,
        )?;
        tx.commit()?;
        self.last_alive = Some(now);
        Ok(alert)
    }

    /// Untitled run: every segment so far moves to the task. Linked run: split at now.
    pub fn link_run(&mut self, now: i64, task_id: String) -> CmdResult<Vec<Alert>> {
        self.ensure_startable(&task_id)?;
        let alerts = self.reconcile(now, false)?;
        let Phase::Focus {
            session_id,
            task_id: current,
            started_at,
            paused_ms,
            paused_since,
            seg_start,
        } = self.phase()?
        else {
            return Ok(alerts);
        };
        if current.as_deref() == Some(task_id.as_str()) {
            return Ok(alerts);
        }
        let deleted = match &current {
            Some(id) if !self.task_exists(id)? => Some(id.clone()),
            _ => None,
        };
        let current = if deleted.is_some() { None } else { current };
        let tx = self.conn.transaction()?;
        let seg_start = match (&current, seg_start) {
            (None, s) => {
                // An untitled run, or the part of a run whose to-do was deleted elsewhere, carries
                // over; time already on other to-dos in this run stays theirs.
                tx.execute(
                    "UPDATE segments SET task_id = ?2 WHERE session_id = ?1
                       AND (task_id IS NULL OR task_id IS ?3)",
                    params![session_id, task_id, deleted],
                )?;
                s
            }
            (Some(old), Some(s)) => {
                Self::insert_segment(&tx, &session_id, Some(old), s, now)?;
                Some(now)
            }
            (Some(_), None) => None,
        };
        Self::write_phase(
            &tx,
            &Phase::Focus {
                session_id,
                task_id: Some(task_id),
                started_at,
                paused_ms,
                paused_since,
                seg_start,
            },
            now,
        )?;
        tx.commit()?;
        Ok(alerts)
    }

    pub fn pause(&mut self, now: i64) -> CmdResult<Vec<Alert>> {
        let alerts = self.reconcile(now, false)?;
        if let Phase::Focus {
            session_id,
            task_id,
            started_at,
            paused_ms,
            paused_since: None,
            seg_start,
        } = self.phase()?
        {
            let tx = self.conn.transaction()?;
            if let Some(s) = seg_start {
                Self::insert_segment(&tx, &session_id, task_id.as_deref(), s, now)?;
            }
            Self::write_phase(
                &tx,
                &Phase::Focus {
                    session_id,
                    task_id,
                    started_at,
                    paused_ms,
                    paused_since: Some(now),
                    seg_start: None,
                },
                now,
            )?;
            tx.commit()?;
        }
        Ok(alerts)
    }

    pub fn resume(&mut self, now: i64) -> CmdResult<Vec<Alert>> {
        let alerts = self.reconcile(now, false)?;
        if let Phase::Focus {
            session_id,
            task_id,
            started_at,
            paused_ms,
            paused_since: Some(since),
            ..
        } = self.phase()?
        {
            let tx = self.conn.transaction()?;
            Self::write_phase(
                &tx,
                &Phase::Focus {
                    session_id,
                    task_id,
                    started_at,
                    paused_ms: paused_ms + (now - since).max(0),
                    paused_since: None,
                    seg_start: Some(now),
                },
                now,
            )?;
            tx.commit()?;
            self.last_alive = Some(now);
        }
        Ok(alerts)
    }

    /// Ends an uncredited focus as partial (US-106). A focus whose deadline already
    /// passed is completed by reconcile first, so it can never become partial.
    pub fn finish(&mut self, now: i64) -> CmdResult<Vec<Alert>> {
        let alerts = self.reconcile(now, false)?;
        if let Phase::Focus {
            session_id,
            task_id,
            seg_start,
            ..
        } = self.phase()?
        {
            let tx = self.conn.transaction()?;
            if let Some(s) = seg_start {
                Self::insert_segment(&tx, &session_id, task_id.as_deref(), s, now)?;
            }
            tx.execute(
                "UPDATE sessions SET outcome = 'partial', ended_at = ?2 WHERE id = ?1 AND outcome = 'running'",
                params![session_id, now],
            )?;
            Self::write_phase(&tx, &Phase::Idle, now)?;
            tx.commit()?;
        }
        Ok(alerts)
    }

    /// Full 5:00 from the click; closes the Outside-cycle gap at the click (D7, US-110/111).
    pub fn start_break(&mut self, now: i64) -> CmdResult<Vec<Alert>> {
        let alerts = self.reconcile(now, false)?;
        match self.phase()? {
            Phase::FocusOver {
                session_id, gap_id, ..
            } => {
                let break_id = new_id();
                let deadline = now + BREAK_MS;
                let tx = self.conn.transaction()?;
                Self::close_gap(&tx, &gap_id, now)?;
                tx.execute(
                    "INSERT INTO breaks (id, device_id, after_session_id, started_at, deadline) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![break_id, self.device_id, session_id, now, deadline],
                )?;
                let water = crate::water::maybe_nudge(&tx, &break_id, now)?;
                let key = format!("break-start:{break_id}");
                let started = Self::claim_alert(&tx, &key, now, "pending")?
                    .then_some(Alert::BreakStarted { key, water });
                Self::write_phase(
                    &tx,
                    &Phase::Break {
                        break_id,
                        after_session_id: Some(session_id),
                        started_at: now,
                        deadline,
                    },
                    now,
                )?;
                tx.commit()?;
                Ok(alerts.into_iter().chain(started).collect())
            }
            Phase::Break { .. } => Ok(alerts),
            _ => Err(CommandError::NotAllowed(
                "A break starts after a completed focus.".into(),
            )),
        }
    }

    /// Sets (never adds) the manual extra focus for one closed gap (TRD §4.4).
    pub fn set_extra_focus(&mut self, gap_id: &str, minutes: i64) -> CmdResult<()> {
        if minutes < 0 {
            return Err(CommandError::Invalid("Minutes can't be negative.".into()));
        }
        let gap: Option<(i64, Option<i64>)> = self
            .conn
            .query_row("SELECT start, end FROM gaps WHERE id = ?1", [gap_id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?;
        let Some((start, end)) = gap else {
            return Err(CommandError::NotFound("That gap no longer exists.".into()));
        };
        let Some(end) = end else {
            return Err(CommandError::NotAllowed(
                "Extra focus can be added once the gap has ended.".into(),
            ));
        };
        let max = (end - start) / 60_000;
        let changed = self.conn.execute(
            "UPDATE gaps SET extra_min = ?2 WHERE id = ?1 AND end IS NOT NULL AND ?2 BETWEEN 0 AND (end - start) / 60000",
            params![gap_id, minutes],
        )?;
        if changed == 0 {
            return Err(CommandError::Invalid(format!(
                "You can add up to {max} min, the time since focus ended."
            )));
        }
        Ok(())
    }

    /// Tags a focus, running or finished, with a category (P15). Setting the same category
    /// again writes nothing, so it queues no sync change.
    pub fn set_session_category(&mut self, session_id: &str, category: &str) -> CmdResult<()> {
        let category = validate_category(category)?;
        let exists = self
            .conn
            .query_row("SELECT 1 FROM sessions WHERE id = ?1", [session_id], |_| {
                Ok(())
            })
            .optional()?
            .is_some();
        if !exists {
            return Err(focus_gone());
        }
        self.conn.execute(
            "UPDATE sessions SET category = ?2 WHERE id = ?1 AND category IS NOT ?2",
            params![session_id, category],
        )?;
        Ok(())
    }

    /// Re-attributes a finished session to one to-do, or to none (US-120, TRD §4.6). Every
    /// segment moves in one transaction, so the minutes, the Pomodoro and any extra focus
    /// follow the to-do; counted time, outcome and credit day are never touched.
    pub fn link_session(&mut self, session_id: &str, task_id: Option<&str>) -> CmdResult<()> {
        let outcome: Option<String> = self
            .conn
            .query_row(
                "SELECT outcome FROM sessions WHERE id = ?1",
                [session_id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(outcome) = outcome else {
            return Err(focus_gone());
        };
        if outcome == "running" {
            return Err(CommandError::NotAllowed(
                "That focus is still running. Name it from Today instead.".into(),
            ));
        }
        if let Some(t) = task_id {
            if !self.task_exists(t)? {
                return Err(task_gone());
            }
        }
        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE segments SET task_id = ?2 WHERE session_id = ?1 AND task_id IS NOT ?2",
            params![session_id, task_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Categories already used in this profile, most used first, always with the default
    /// (P15). Read-only: a suggestion list, never a fixed taxonomy.
    pub fn categories(&self) -> CmdResult<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT category, COUNT(*) AS uses FROM sessions
             GROUP BY category ORDER BY uses DESC, category LIMIT 12",
        )?;
        let mut used: Vec<String> = stmt
            .query_map([], |r| r.get(0))?
            .collect::<Result<Vec<_>, _>>()?;
        if !used.iter().any(|c| c == DEFAULT_CATEGORY) {
            used.push(DEFAULT_CATEGORY.into());
        }
        Ok(used)
    }

    /// Interruption recovery (P5, TRD §3.1 GapPending rows).
    pub fn resolve_gap(&mut self, answered_at: i64, answer: GapAnswer) -> CmdResult<Vec<Alert>> {
        let Phase::GapPending {
            session_id,
            task_id,
            started_at,
            paused_ms,
            deadline,
            gap_start,
            gap_end,
        } = self.phase()?
        else {
            return Ok(Vec::new());
        };
        let tx = self.conn.transaction()?;
        let resume_from = match answer {
            GapAnswer::Discard => Some(gap_start),
            GapAnswer::Keep if deadline <= gap_end => {
                Self::insert_segment(&tx, &session_id, task_id.as_deref(), gap_start, deadline)?;
                if Self::complete_focus(&tx, &session_id, deadline, answered_at)? {
                    Self::claim_alert(
                        &tx,
                        &format!("focus-done:{session_id}"),
                        answered_at,
                        "suppressed",
                    )?;
                    if answered_at >= deadline + REMIND_AFTER_MS {
                        Self::claim_alert(
                            &tx,
                            &format!("remind:{session_id}"),
                            answered_at,
                            "suppressed",
                        )?;
                    }
                }
                None
            }
            GapAnswer::Keep => {
                Self::insert_segment(&tx, &session_id, task_id.as_deref(), gap_start, gap_end)?;
                Some(gap_end)
            }
        };
        if let Some(resume_from) = resume_from {
            Self::write_phase(
                &tx,
                &Phase::Focus {
                    session_id,
                    task_id,
                    started_at,
                    paused_ms: paused_ms + (answered_at - resume_from).max(0),
                    paused_since: None,
                    seg_start: Some(answered_at),
                },
                answered_at,
            )?;
        }
        tx.commit()?;
        self.last_alive = Some(answered_at);
        self.reconcile(answered_at, false)
    }

    /// Quit (P7): focus ends partial unless 0:00 already passed; break keeps its deadline;
    /// Outside cycle after a focus closes its gap; a pending gap waits for the next launch.
    pub fn confirm_quit(&mut self, now: i64) -> CmdResult<Vec<Alert>> {
        let mut alerts = self.reconcile(now, false)?;
        match self.phase()? {
            Phase::Focus { .. } => alerts.extend(self.finish(now)?),
            Phase::FocusOver { gap_id, .. } => {
                let tx = self.conn.transaction()?;
                Self::close_gap(&tx, &gap_id, now)?;
                Self::write_phase(&tx, &Phase::Idle, now)?;
                tx.commit()?;
            }
            _ => {
                self.conn
                    .execute("UPDATE runtime SET heartbeat_at = ?1 WHERE id = 1", [now])?;
            }
        }
        Ok(alerts)
    }

    pub fn task_create(
        &mut self,
        now: i64,
        title: &str,
        estimate: Option<i64>,
    ) -> CmdResult<String> {
        let title = validate_title(title)?;
        let estimate = validate_estimate(estimate)?;
        let id = new_id();
        self.conn.execute(
            "INSERT INTO tasks (id, title, estimate, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![id, title, estimate, now],
        )?;
        Ok(id)
    }

    pub fn task_set_done(&mut self, now: i64, task_id: &str, done: bool) -> CmdResult<()> {
        let changed = self.conn.execute(
            "UPDATE tasks SET done_at = CASE WHEN ?2 THEN COALESCE(done_at, ?3) ELSE NULL END WHERE id = ?1 AND deleted = 0",
            params![task_id, done, now],
        )?;
        if changed == 0 {
            return Err(task_gone());
        }
        Ok(())
    }

    /// Renames a to-do (US-128). The running timer is never touched; the same title is a no-op,
    /// so no sync change is queued for it.
    pub fn task_rename(&mut self, task_id: &str, title: &str) -> CmdResult<()> {
        let title = validate_title(title)?;
        let current: Option<String> = self
            .conn
            .query_row(
                "SELECT title FROM tasks WHERE id = ?1 AND deleted = 0",
                [task_id],
                |r| r.get(0),
            )
            .optional()?;
        match current {
            None => Err(task_gone()),
            Some(t) if t == title => Ok(()),
            Some(_) => {
                self.conn.execute(
                    "UPDATE tasks SET title = ?2 WHERE id = ?1 AND deleted = 0",
                    params![task_id, title],
                )?;
                Ok(())
            }
        }
    }

    /// The task the current focus or keep/discard question is about, if any.
    fn task_in_play(phase: &Phase) -> Option<&String> {
        match phase {
            Phase::Focus { task_id, .. } | Phase::GapPending { task_id, .. } => task_id.as_ref(),
            _ => None,
        }
    }

    /// Deletes a to-do as a tombstone (US-128, TRD §6.3): its sessions keep their minutes and
    /// Pomodoros and read as untitled. The subject of a running, paused or pending focus can't
    /// be deleted, so a delete never interrupts the timer.
    pub fn task_delete(&mut self, task_id: &str) -> CmdResult<()> {
        self.tasks_delete(&[task_id.to_owned()])
    }

    /// Deletes several to-dos as [`Engine::task_delete`] does, all or none: one in the current
    /// focus refuses them all. Any that are already gone are left out (NAU-1345).
    pub fn tasks_delete(&mut self, task_ids: &[String]) -> CmdResult<()> {
        let phase = self.phase()?;
        let in_play = Self::task_in_play(&phase).filter(|id| task_ids.contains(id));
        if in_play.map_or(Ok(false), |id| self.task_exists(id))? {
            return Err(CommandError::NotAllowed(
                "This to-do is in the current focus. Finish it or switch to-dos before deleting."
                    .into(),
            ));
        }
        let tx = self.conn.transaction()?;
        let mut deleted = 0;
        for id in task_ids {
            deleted += tx.execute(
                "UPDATE tasks SET deleted = 1 WHERE id = ?1 AND deleted = 0",
                [id],
            )?;
        }
        tx.commit()?;
        if deleted == 0 {
            return Err(task_gone());
        }
        Ok(())
    }

    /// Effort per task from finished sessions only (D5, US-112). Archived to-dos are left out.
    pub fn tasks(&self) -> CmdResult<Vec<TaskView>> {
        self.task_views(false, self.session_task()?.as_deref())
    }

    /// Archived to-dos with the same effort, most recently archived first (NAU-353).
    pub fn archived_tasks(&self) -> CmdResult<Vec<TaskView>> {
        self.task_views(true, self.session_task()?.as_deref())
    }

    /// Effort is totalled once per to-do, not looked up again for each one: this runs every
    /// second, over every finished session. Only listed to-dos are totalled, so a damaged record
    /// that belongs to none of them can't fail the list.
    fn task_views_sql(archived: bool) -> String {
        // The current session's to-do keeps its Today row, even when another computer archived
        // it meanwhile, so its controls never disappear mid-focus.
        Self::task_query(if archived {
            "t.archived_at IS NOT NULL AND t.id IS NOT ?1"
        } else {
            "(t.archived_at IS NULL OR t.id IS ?1)"
        })
    }

    fn task_query(filter: &str) -> String {
        format!(
            "WITH listed AS (
               SELECT * FROM tasks t WHERE t.deleted = 0 AND {filter}
             ),
             credit AS (
               SELECT s.id AS session_id,
                      (SELECT task_id FROM segments g WHERE g.session_id = s.id ORDER BY g.end DESC, g.id DESC LIMIT 1) AS task_id,
                      COALESCE(gp.extra_min, 0) AS extra_min
               FROM sessions s LEFT JOIN gaps gp ON gp.session_id = s.id
               WHERE s.outcome = 'completed'
             ),
             credited AS (
               SELECT task_id, COUNT(*) AS pomodoros, SUM(extra_min) * 60000 AS extra_ms
               FROM credit WHERE task_id IN (SELECT id FROM listed) GROUP BY task_id
             ),
             spent AS (
               SELECT g.task_id, SUM(g.end - g.start) AS ms,
                      SUM(CASE WHEN s.outcome = 'partial' THEN g.end - g.start ELSE 0 END) AS partial_ms
               FROM segments g JOIN sessions s ON s.id = g.session_id
               WHERE s.outcome != 'running' AND g.task_id IN (SELECT id FROM listed)
               GROUP BY g.task_id
             )
             SELECT t.id, t.title, t.estimate, t.done_at, t.created_at,
               COALESCE(c.pomodoros, 0),
               COALESCE(p.ms, 0) + COALESCE(c.extra_ms, 0),
               COALESCE(p.partial_ms, 0),
               t.archived_at
             FROM listed t
             LEFT JOIN credited c ON c.task_id = t.id
             LEFT JOIN spent p ON p.task_id = t.id"
        )
    }

    fn task_views(&self, archived: bool, keep: Option<&str>) -> CmdResult<Vec<TaskView>> {
        let mut stmt = self.conn.prepare_cached(&Self::task_views_sql(archived))?;
        let rows = stmt.query_map([keep], Self::task_row)?;
        let mut tasks = rows.collect::<Result<Vec<_>, _>>()?;
        Self::sort_tasks(&mut tasks, archived);
        Ok(tasks)
    }

    fn task_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<TaskView> {
        Ok(TaskView {
            id: r.get(0)?,
            title: r.get(1)?,
            estimate: r.get(2)?,
            done_at: r.get(3)?,
            created_at: r.get(4)?,
            pomodoros: r.get(5)?,
            focus_ms: r.get(6)?,
            partial_ms: r.get(7)?,
            archived_at: r.get(8)?,
        })
    }

    fn sort_tasks(tasks: &mut [TaskView], archived: bool) {
        if archived {
            tasks.sort_unstable_by(|a, b| {
                b.archived_at
                    .cmp(&a.archived_at)
                    .then_with(|| a.created_at.cmp(&b.created_at))
                    .then_with(|| a.id.cmp(&b.id))
            });
        } else {
            tasks.sort_unstable_by(|a, b| {
                (
                    a.done_at.is_some(),
                    a.done_at.unwrap_or(a.created_at),
                    &a.id,
                )
                    .cmp(&(
                        b.done_at.is_some(),
                        b.done_at.unwrap_or(b.created_at),
                        &b.id,
                    ))
            });
        }
    }

    fn snapshot_tasks(&self, keep: Option<&str>) -> CmdResult<(Vec<TaskView>, Vec<TaskView>)> {
        let mut stmt = self.conn.prepare_cached(&Self::task_query("1"))?;
        let (mut tasks, mut archived) = (Vec::new(), Vec::new());
        for row in stmt.query_map([], Self::task_row)? {
            let task = row?;
            if task.archived_at.is_some() && Some(task.id.as_str()) != keep {
                archived.push(task);
            } else {
                tasks.push(task);
            }
        }
        Self::sort_tasks(&mut tasks, false);
        Self::sort_tasks(&mut archived, true);
        Ok((tasks, archived))
    }

    fn last_session_task(&self, session_id: &str) -> CmdResult<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT task_id FROM segments WHERE session_id = ?1 ORDER BY end DESC, id DESC LIMIT 1",
                [session_id],
                |r| r.get(0),
            )
            .optional()?
            .flatten())
    }

    /// The to-do the current session is about, while one is showing: a running, paused or
    /// away focus, or a finished focus still waiting for its break.
    fn session_task(&self) -> CmdResult<Option<String>> {
        self.session_task_for(&self.phase()?)
    }

    fn session_task_for(&self, phase: &Phase) -> CmdResult<Option<String>> {
        match phase {
            Phase::FocusOver { session_id, .. } => self.last_session_task(session_id),
            _ => Ok(Self::task_in_play(phase).cloned()),
        }
    }

    /// To-dos Start fresh would archive now (NAU-353): listed in Today, created before today's
    /// local midnight, not checked off today, without focus time today, and not the to-do of
    /// the current session.
    pub fn older_task_ids(&self, now: i64) -> CmdResult<Vec<String>> {
        self.older_task_ids_excluding(now, self.session_task()?.as_deref())
    }

    fn older_task_ids_excluding(&self, now: i64, keep: Option<&str>) -> CmdResult<Vec<String>> {
        let (start, _) = local_midnight_bounds(now);
        let mut stmt = self.conn.prepare(
            "SELECT t.id FROM tasks t
             WHERE t.deleted = 0 AND t.archived_at IS NULL AND t.created_at < ?1
               AND (t.done_at IS NULL OR t.done_at < ?1)
               AND NOT EXISTS (SELECT 1 FROM segments g WHERE g.task_id = t.id AND g.end >= ?1)
               AND t.id IS NOT ?2
             ORDER BY (t.done_at IS NOT NULL), COALESCE(t.done_at, t.created_at), t.id",
        )?;
        let ids = stmt
            .query_map(params![start, keep], |r| r.get(0))?
            .collect::<Result<Vec<String>, _>>()?;
        Ok(ids)
    }

    /// Start fresh (NAU-353): archives the named to-dos that are still older at `now`, so a to-do
    /// that became today's work after the offer was shown stays. Rows, effort and History are
    /// kept. Returns the ids archived.
    pub fn tasks_archive(&mut self, now: i64, task_ids: &[String]) -> CmdResult<Vec<String>> {
        let eligible = self.older_task_ids(now)?;
        let chosen: Vec<String> = eligible
            .into_iter()
            .filter(|id| task_ids.contains(id))
            .collect();
        let tx = self.conn.transaction()?;
        for id in &chosen {
            tx.execute(
                "UPDATE tasks SET archived_at = ?2 WHERE id = ?1 AND deleted = 0 AND archived_at IS NULL",
                params![id, now],
            )?;
        }
        tx.commit()?;
        Ok(chosen)
    }

    /// Brings archived to-dos back to Today as they were (NAU-353).
    pub fn tasks_restore(&mut self, task_ids: &[String]) -> CmdResult<()> {
        let tx = self.conn.transaction()?;
        let mut restored = 0;
        for id in task_ids {
            restored += tx.execute(
                "UPDATE tasks SET archived_at = NULL WHERE id = ?1 AND deleted = 0 AND archived_at IS NOT NULL",
                [id],
            )?;
        }
        tx.commit()?;
        if restored == 0 {
            return Err(CommandError::NotFound(
                "That to-do isn't archived anymore.".into(),
            ));
        }
        Ok(())
    }

    /// Today's totals (P12): segment time clipped to the local day, extra focus on its gap's day,
    /// Pomodoros on their credit day.
    pub fn day_stats(&self, now: i64) -> CmdResult<DayStats> {
        let (start, end) = local_midnight_bounds(now);
        let pomodoros: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM sessions WHERE outcome = 'completed' AND credit_day = ?1",
            [local_day(now)],
            |r| r.get(0),
        )?;
        let (seg_ms, partial_ms): (i64, i64) = self.conn.query_row(
            "SELECT COALESCE(SUM(MIN(g.end, ?2) - MAX(g.start, ?1)), 0),
                    COALESCE(SUM(CASE WHEN s.outcome = 'partial' THEN MIN(g.end, ?2) - MAX(g.start, ?1) ELSE 0 END), 0)
             FROM segments g JOIN sessions s ON s.id = g.session_id
             WHERE s.outcome != 'running' AND g.end > ?1 AND g.start < ?2",
            params![start, end],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let extra_ms: i64 = self.conn.query_row(
            "SELECT COALESCE(SUM(extra_min), 0) * 60000 FROM gaps WHERE start >= ?1 AND start < ?2",
            params![start, end],
            |r| r.get(0),
        )?;
        Ok(DayStats {
            pomodoros,
            focus_ms: seg_ms + extra_ms,
            partial_ms,
        })
    }

    /// The break whose "Water?" card is open: only while the break is running. When the break
    /// ends the card goes with it, so no surface shows it and nothing can answer it any more.
    fn current_break(phase: &Phase) -> Option<&str> {
        let Phase::Break { break_id, .. } = phase else {
            return None;
        };
        Some(break_id)
    }

    /// Logs a drink, or answers one nudge by id. Never writes the timer phase.
    pub fn water_log(
        &mut self,
        now: i64,
        kind: WaterKind,
        nudge_id: Option<&str>,
    ) -> CmdResult<()> {
        self.water_drink(now, kind, nudge_id, &DrinkInput::default())
    }

    /// Logs a drink of a given serving or amount (or answers a nudge with the header's
    /// serving). Never writes the timer phase.
    pub fn water_drink(
        &mut self,
        now: i64,
        kind: WaterKind,
        nudge_id: Option<&str>,
        drink: &DrinkInput,
    ) -> CmdResult<()> {
        let phase = self.phase()?;
        crate::water::log(
            &mut self.conn,
            now,
            kind,
            nudge_id,
            Self::current_break(&phase),
            drink,
        )
    }

    /// Removes one logged drink as a correction; `water_restore` brings it back moments later.
    pub fn water_remove(&mut self, now: i64, drink_id: &str) -> CmdResult<()> {
        crate::water::remove(&mut self.conn, now, drink_id)
    }

    pub fn water_restore(&mut self, now: i64, drink_id: &str) -> CmdResult<()> {
        crate::water::restore(&mut self.conn, now, drink_id)
    }

    pub fn water_servings(&mut self, servings: Vec<Serving>, default_id: &str) -> CmdResult<()> {
        crate::water::save_servings(&mut self.conn, servings, default_id)
    }

    pub fn water_target(&mut self, drinks: Option<i64>, ml: Option<i64>) -> CmdResult<()> {
        crate::water::save_target(&mut self.conn, drinks, ml)
    }

    pub fn water_hours(&mut self, hours: Option<(i64, i64)>) -> CmdResult<()> {
        crate::water::save_hours(&mut self.conn, hours)
    }

    pub fn water_settings(&mut self, now: i64, settings: WaterSettings) -> CmdResult<()> {
        crate::water::save_settings(&mut self.conn, now, settings)
    }

    /// Saves which landscape Scene draws (NAU-386). Only the view preference changes.
    pub fn set_scenery(&mut self, scenery: &str) -> CmdResult<()> {
        if !crate::model::SCENERIES.contains(&scenery) {
            return Err(CommandError::Invalid(format!("unknown scenery: {scenery}")));
        }
        db::put_meta(&self.conn, "scenery", scenery)?;
        Ok(())
    }

    fn scenery(&self) -> CmdResult<&'static str> {
        let saved = db::meta(&self.conn, "scenery")?;
        let all = crate::model::SCENERIES;
        Ok(saved
            .and_then(|v| all.into_iter().find(|s| *s == v))
            .unwrap_or(all[0]))
    }

    /// Undoes a just-logged drink, leaving the timer and earlier dated logs untouched.
    pub fn water_undo(&mut self, now: i64, drink_id: &str) -> CmdResult<()> {
        crate::water::undo(&mut self.conn, now, drink_id)
    }

    fn session_category(&self, session_id: &str) -> CmdResult<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT category FROM sessions WHERE id = ?1",
                [session_id],
                |r| r.get(0),
            )
            .optional()?)
    }

    fn gap_edit_for(&self, session_id: &str) -> CmdResult<Option<GapEdit>> {
        let row: Option<(String, i64, Option<i64>, i64)> = self
            .conn
            .query_row(
                "SELECT id, start, end, extra_min FROM gaps WHERE session_id = ?1",
                [session_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let Some((gap_id, start, Some(end), extra_min)) = row else {
            return Ok(None);
        };
        let task_id = self.last_session_task(session_id)?;
        Ok(Some(GapEdit {
            gap_id,
            max_minutes: (end - start) / 60_000,
            extra_min,
            task_title: self.task_title(task_id.as_deref())?,
        }))
    }

    fn fill_session(
        &self,
        snap: &mut Snapshot,
        session_id: String,
        task_id: Option<String>,
    ) -> CmdResult<()> {
        let (live_id, title) = match task_id {
            Some(id) => match self.live_task(&id)? {
                Some((title, _)) => (Some(id), Some(title)),
                None => (None, None),
            },
            None => (None, None),
        };
        snap.task_id = live_id;
        snap.task_title = title;
        snap.session_category = self.session_category(&session_id)?;
        snap.session_id = Some(session_id);
        Ok(())
    }

    pub fn snapshot(&self, now: i64) -> CmdResult<Snapshot> {
        let phase = self.phase()?;
        let keep = self.session_task_for(&phase)?;
        let (tasks, archived) = self.snapshot_tasks(keep.as_deref())?;
        let mut snap = Snapshot {
            profile: self.profile.clone(),
            phase: phase.name(),
            now_ms: now,
            session_id: None,
            task_id: None,
            task_title: None,
            paused: false,
            deadline_ms: None,
            remaining_ms: None,
            gap_start_ms: None,
            badge: false,
            break_deadline_ms: None,
            away_ms: None,
            gap_edit: None,
            categories: self.categories()?,
            session_category: None,
            today: self.day_stats(now)?,
            tasks,
            older_task_ids: self.older_task_ids_excluding(now, keep.as_deref())?,
            archived,
            water: crate::water::view(
                &self.conn,
                now,
                local_midnight_bounds(now),
                Self::current_break(&phase),
            )?,
            scenery: self.scenery()?,
        };
        match phase {
            Phase::Idle | Phase::BreakOver { .. } => {}
            Phase::Focus {
                session_id,
                task_id,
                started_at,
                paused_ms,
                paused_since,
                ..
            } => {
                let deadline = focus_deadline(started_at, paused_ms);
                self.fill_session(&mut snap, session_id, task_id)?;
                match paused_since {
                    Some(since) => {
                        snap.paused = true;
                        snap.remaining_ms = Some((deadline - since).max(0));
                    }
                    None => {
                        snap.deadline_ms = Some(deadline);
                        snap.remaining_ms = Some((deadline - now).max(0));
                    }
                }
            }
            Phase::FocusOver {
                session_id,
                gap_start,
                ..
            } => {
                self.fill_session(&mut snap, session_id, keep)?;
                snap.gap_start_ms = Some(gap_start);
                snap.badge = now >= gap_start + REMIND_AFTER_MS;
            }
            Phase::Break {
                deadline,
                after_session_id,
                ..
            } => {
                snap.break_deadline_ms = Some(deadline);
                snap.remaining_ms = Some((deadline - now).max(0));
                if let Some(s) = after_session_id {
                    snap.gap_edit = self.gap_edit_for(&s)?;
                }
            }
            Phase::GapPending {
                session_id,
                task_id,
                deadline,
                gap_start,
                gap_end,
                ..
            } => {
                self.fill_session(&mut snap, session_id, task_id)?;
                snap.away_ms = Some(gap_end - gap_start);
                snap.remaining_ms = Some((deadline - gap_start).max(0));
            }
        }
        Ok(snap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::StatementStatus;

    /// SQLite steps to list `n` to-dos with one completed focus each.
    fn steps_to_list(n: i64) -> i32 {
        let e = Engine::open_in_memory(0).unwrap();
        e.conn
            .execute_batch(&format!(
                "WITH RECURSIVE i(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM i WHERE n < {n})
                 INSERT INTO tasks (id, title, created_at) SELECT 't' || n, 'To-do', n FROM i;
                 INSERT INTO sessions (id, device_id, started_at, outcome, credited_at)
                   SELECT 's' || id, 'd', created_at, 'completed', created_at FROM tasks;
                 INSERT INTO segments (session_id, task_id, start, end)
                   SELECT 's' || id, id, created_at, created_at + 60000 FROM tasks;"
            ))
            .unwrap();
        let mut stmt = e.conn.prepare(&Engine::task_views_sql(false)).unwrap();
        let credited: Vec<i64> = stmt
            .query_map([None::<String>], |r| r.get(5))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(credited, vec![1; n as usize]);
        stmt.get_status(StatementStatus::VmStep)
    }

    /// The list is read every second, so its work may grow with the profile but not multiply
    /// to-dos by sessions: twice the profile is about twice the work, not four times.
    #[test]
    fn listing_to_dos_does_not_rescan_every_session_for_each_to_do() {
        let (small, twice) = (steps_to_list(100), steps_to_list(200));
        assert!(twice < small * 3, "{small} steps grew to {twice}");
    }

    /// Sync accepts any `end >= start`, so two such segments overflow a sum.
    #[test]
    fn damaged_time_on_no_listed_to_do_leaves_the_list_readable() {
        let e = Engine::open_in_memory(0).unwrap();
        e.conn
            .execute_batch(
                "INSERT INTO tasks (id, title, created_at) VALUES ('t', 'To-do', 1);
                 INSERT INTO sessions (id, device_id, started_at, outcome) VALUES ('s', 'd', 0, 'partial');
                 INSERT INTO segments (session_id, task_id, start, end)
                   VALUES ('s', NULL, 0, 5000000000000000000), ('s', NULL, 0, 5000000000000000000);",
            )
            .unwrap();
        let tasks = e.tasks().unwrap();
        assert_eq!(tasks.len(), 1);
        assert_eq!((tasks[0].id.as_str(), tasks[0].focus_ms), ("t", 0));
    }
}
