use chrono::{Local, LocalResult, NaiveTime, TimeZone};
use rusqlite::{params, Connection, OptionalExtension};
use uuid::Uuid;

use crate::db;
use crate::model::*;

/// The single owner of the timer phase. Every input runs `reconcile` first (TRD §3.1),
/// except `resolve_gap`, and every state change commits in one transaction.
pub struct Engine {
    conn: Connection,
    device_id: String,
    /// Last moment the process is known to have been alive and ticking.
    last_alive: Option<i64>,
    last_heartbeat_write: i64,
}

fn new_id() -> String {
    Uuid::now_v7().to_string()
}

pub fn local_day(ms: i64) -> String {
    match Local.timestamp_millis_opt(ms) {
        LocalResult::Single(t) | LocalResult::Ambiguous(t, _) => t.format("%Y-%m-%d").to_string(),
        LocalResult::None => String::from("1970-01-01"),
    }
}

fn local_midnight_bounds(now: i64) -> (i64, i64) {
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

pub fn validate_title(title: &str) -> CmdResult<String> {
    let t = title.trim();
    if t.is_empty() {
        return Err(CommandError::Invalid("Give the to-do a title.".into()));
    }
    if t.chars().count() > TITLE_MAX {
        return Err(CommandError::Invalid(format!(
            "Keep the title under {TITLE_MAX} characters."
        )));
    }
    Ok(t.to_string())
}

pub fn validate_estimate(estimate: Option<i64>) -> CmdResult<Option<i64>> {
    match estimate {
        Some(e) if !(1..=4).contains(&e) => Err(CommandError::Invalid(
            "Estimate is 1 to 4 Pomodoros.".into(),
        )),
        other => Ok(other),
    }
}

impl Engine {
    pub fn open(path: &std::path::Path, now: i64) -> CmdResult<Self> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        Self::with_connection(conn, now)
    }

    pub fn open_in_memory(now: i64) -> CmdResult<Self> {
        Self::with_connection(Connection::open_in_memory()?, now)
    }

    fn with_connection(mut conn: Connection, now: i64) -> CmdResult<Self> {
        db::migrate(&mut conn)?;
        let device_id: Option<String> = conn
            .query_row("SELECT value FROM meta WHERE key = 'device_id'", [], |r| {
                r.get(0)
            })
            .optional()?;
        let device_id = match device_id {
            Some(d) => d,
            None => {
                let d = new_id();
                conn.execute(
                    "INSERT INTO meta (key, value) VALUES ('device_id', ?1)",
                    [&d],
                )?;
                d
            }
        };
        conn.execute(
            "INSERT OR IGNORE INTO runtime (id, phase_json, heartbeat_at) VALUES (1, ?1, ?2)",
            params![serde_json::to_string(&Phase::Idle)?, now],
        )?;
        let heartbeat: Option<i64> =
            conn.query_row("SELECT heartbeat_at FROM runtime WHERE id = 1", [], |r| {
                r.get(0)
            })?;
        Ok(Self {
            conn,
            device_id,
            last_alive: heartbeat,
            last_heartbeat_write: heartbeat.unwrap_or(now),
        })
    }

    pub fn phase(&self) -> CmdResult<Phase> {
        let json: String =
            self.conn
                .query_row("SELECT phase_json FROM runtime WHERE id = 1", [], |r| {
                    r.get(0)
                })?;
        Ok(serde_json::from_str(&json)?)
    }

    fn write_phase(tx: &rusqlite::Transaction<'_>, phase: &Phase, now: i64) -> CmdResult<()> {
        tx.execute(
            "UPDATE runtime SET phase_json = ?1, heartbeat_at = ?2 WHERE id = 1",
            params![serde_json::to_string(phase)?, now],
        )?;
        Ok(())
    }

    /// Inserts an at-most-once notification key. Returns true only the first time.
    fn claim_alert(
        tx: &rusqlite::Transaction<'_>,
        key: &str,
        now: i64,
        result: &str,
    ) -> CmdResult<bool> {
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

    fn task_title(&self, task_id: Option<&str>) -> CmdResult<Option<String>> {
        let Some(id) = task_id else { return Ok(None) };
        Ok(self
            .conn
            .query_row("SELECT title FROM tasks WHERE id = ?1", [id], |r| r.get(0))
            .optional()?)
    }

    fn insert_segment(
        tx: &rusqlite::Transaction<'_>,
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

    /// The scheduler's 1 Hz input. Records liveness and runs reconcile.
    pub fn tick(&mut self, now: i64) -> CmdResult<Vec<Alert>> {
        let alerts = self.reconcile(now, false)?;
        self.mark_alive(now)?;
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
        tx: &rusqlite::Transaction<'_>,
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
        Ok(self
            .conn
            .query_row(
                "SELECT 1 FROM tasks WHERE id = ?1 AND deleted = 0",
                [task_id],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    pub fn start_focus(&mut self, now: i64, task_id: Option<String>) -> CmdResult<Vec<Alert>> {
        if let Some(t) = &task_id {
            if !self.task_exists(t)? {
                return Err(CommandError::NotFound(
                    "That to-do no longer exists.".into(),
                ));
            }
        }
        let alerts = self.reconcile(now, false)?;
        match self.phase()? {
            Phase::Idle | Phase::BreakOver { .. } => self.begin_session(now, task_id)?,
            Phase::FocusOver { gap_id, .. } => {
                let tx = self.conn.transaction()?;
                tx.execute(
                    "UPDATE gaps SET end = ?2 WHERE id = ?1 AND end IS NULL",
                    params![gap_id, now],
                )?;
                tx.commit()?;
                self.begin_session(now, task_id)?;
            }
            Phase::Focus {
                task_id: current, ..
            } => {
                if let Some(t) = task_id {
                    if current.as_deref() != Some(t.as_str()) {
                        self.link_run(now, t)?;
                    }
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

    fn begin_session(&mut self, now: i64, task_id: Option<String>) -> CmdResult<()> {
        let session_id = new_id();
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO sessions (id, device_id, started_at, outcome) VALUES (?1, ?2, ?3, 'running')",
            params![session_id, self.device_id, now],
        )?;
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
        Ok(())
    }

    /// Untitled run: every segment so far moves to the task. Linked run: split at now.
    pub fn link_run(&mut self, now: i64, task_id: String) -> CmdResult<Vec<Alert>> {
        if !self.task_exists(&task_id)? {
            return Err(CommandError::NotFound(
                "That to-do no longer exists.".into(),
            ));
        }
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
        let tx = self.conn.transaction()?;
        let seg_start = match (&current, seg_start) {
            (None, s) => {
                tx.execute(
                    "UPDATE segments SET task_id = ?2 WHERE session_id = ?1",
                    params![session_id, task_id],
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
                let tx = self.conn.transaction()?;
                tx.execute(
                    "UPDATE gaps SET end = ?2 WHERE id = ?1 AND end IS NULL",
                    params![gap_id, now],
                )?;
                tx.execute(
                    "INSERT INTO breaks (id, device_id, after_session_id, started_at, deadline) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![break_id, self.device_id, session_id, now, now + BREAK_MS],
                )?;
                Self::write_phase(
                    &tx,
                    &Phase::Break {
                        break_id,
                        after_session_id: Some(session_id),
                        started_at: now,
                        deadline: now + BREAK_MS,
                    },
                    now,
                )?;
                tx.commit()?;
                Ok(alerts)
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
        match answer {
            GapAnswer::Discard => {
                Self::write_phase(
                    &tx,
                    &Phase::Focus {
                        session_id,
                        task_id,
                        started_at,
                        paused_ms: paused_ms + (answered_at - gap_start).max(0),
                        paused_since: None,
                        seg_start: Some(answered_at),
                    },
                    answered_at,
                )?;
            }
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
            }
            GapAnswer::Keep => {
                Self::insert_segment(&tx, &session_id, task_id.as_deref(), gap_start, gap_end)?;
                Self::write_phase(
                    &tx,
                    &Phase::Focus {
                        session_id,
                        task_id,
                        started_at,
                        paused_ms: paused_ms + (answered_at - gap_end).max(0),
                        paused_since: None,
                        seg_start: Some(answered_at),
                    },
                    answered_at,
                )?;
            }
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
                tx.execute(
                    "UPDATE gaps SET end = ?2 WHERE id = ?1 AND end IS NULL",
                    params![gap_id, now],
                )?;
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
            return Err(CommandError::NotFound(
                "That to-do no longer exists.".into(),
            ));
        }
        Ok(())
    }

    /// Effort per task from finished sessions only (D5, US-112).
    pub fn tasks(&self) -> CmdResult<Vec<TaskView>> {
        let mut stmt = self.conn.prepare(
            "WITH credit AS (
               SELECT s.id AS session_id,
                      (SELECT task_id FROM segments g WHERE g.session_id = s.id ORDER BY g.end DESC, g.id DESC LIMIT 1) AS task_id,
                      COALESCE(gp.extra_min, 0) AS extra_min
               FROM sessions s LEFT JOIN gaps gp ON gp.session_id = s.id
               WHERE s.outcome = 'completed'
             )
             SELECT t.id, t.title, t.estimate, t.done_at, t.created_at,
               (SELECT COUNT(*) FROM credit c WHERE c.task_id = t.id),
               (SELECT COALESCE(SUM(g.end - g.start), 0) FROM segments g JOIN sessions s ON s.id = g.session_id
                  WHERE g.task_id = t.id AND s.outcome != 'running')
                 + (SELECT COALESCE(SUM(c.extra_min), 0) * 60000 FROM credit c WHERE c.task_id = t.id),
               (SELECT COALESCE(SUM(g.end - g.start), 0) FROM segments g JOIN sessions s ON s.id = g.session_id
                  WHERE g.task_id = t.id AND s.outcome = 'partial')
             FROM tasks t WHERE t.deleted = 0
             ORDER BY (t.done_at IS NOT NULL), COALESCE(t.done_at, t.created_at), t.id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(TaskView {
                id: r.get(0)?,
                title: r.get(1)?,
                estimate: r.get(2)?,
                done_at: r.get(3)?,
                created_at: r.get(4)?,
                pomodoros: r.get(5)?,
                focus_ms: r.get(6)?,
                partial_ms: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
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
        let task_id: Option<String> = self
            .conn
            .query_row(
                "SELECT task_id FROM segments WHERE session_id = ?1 ORDER BY end DESC, id DESC LIMIT 1",
                [session_id],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        Ok(Some(GapEdit {
            gap_id,
            max_minutes: (end - start) / 60_000,
            extra_min,
            task_title: self.task_title(task_id.as_deref())?,
        }))
    }

    pub fn snapshot(&self, now: i64) -> CmdResult<Snapshot> {
        let phase = self.phase()?;
        let mut snap = Snapshot {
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
            today: self.day_stats(now)?,
            tasks: self.tasks()?,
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
                snap.task_title = self.task_title(task_id.as_deref())?;
                snap.session_id = Some(session_id);
                snap.task_id = task_id;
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
                let task_id: Option<String> = self
                    .conn
                    .query_row(
                        "SELECT task_id FROM segments WHERE session_id = ?1 ORDER BY end DESC, id DESC LIMIT 1",
                        [&session_id],
                        |r| r.get(0),
                    )
                    .optional()?
                    .flatten();
                snap.task_title = self.task_title(task_id.as_deref())?;
                snap.task_id = task_id;
                snap.session_id = Some(session_id);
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
                snap.task_title = self.task_title(task_id.as_deref())?;
                snap.session_id = Some(session_id);
                snap.task_id = task_id;
                snap.away_ms = Some(gap_end - gap_start);
                snap.remaining_ms = Some((deadline - gap_start).max(0));
            }
        }
        Ok(snap)
    }
}
