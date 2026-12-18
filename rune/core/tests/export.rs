//! Export (US-121): CSV and JSON of the active profile that add up to History, open cleanly in
//! a spreadsheet, and carry nothing that identifies the account or this computer.
use std::sync::atomic::{AtomicU32, Ordering};

use chrono::{Local, NaiveDate, TimeZone};
use rusqlite::Connection;
use work_time_core::engine::Engine;
use work_time_core::export::{save, ExportFormat};
use work_time_core::water::WaterKind;

const MIN: i64 = 60_000;
const STEP: i64 = 10_000;
static N: AtomicU32 = AtomicU32::new(0);

fn at(d: u32, h: u32, m: u32) -> i64 {
    let naive = NaiveDate::from_ymd_opt(2026, 12, d)
        .unwrap()
        .and_hms_opt(h, m, 0)
        .unwrap();
    Local
        .from_local_datetime(&naive)
        .earliest()
        .unwrap()
        .timestamp_millis()
}

fn run(e: &mut Engine, from: i64, to: i64) {
    let mut t = from + STEP;
    while t < to {
        e.tick(t).unwrap();
        t += STEP;
    }
    e.tick(to).unwrap();
}

fn full_focus(e: &mut Engine, start: i64, task: Option<String>) -> i64 {
    e.start_focus(start, task).unwrap();
    let deadline = start + 25 * MIN;
    run(e, start, deadline + 1_000);
    deadline
}

/// Two weeks of work: a midnight-crossing Pomodoro, extra focus, a partial, a break, a done
/// and a deleted to-do, tricky titles and water logs.
fn worked() -> (Engine, i64, Vec<String>, Connection) {
    let t0 = at(14, 9, 0);
    let dir = std::env::temp_dir().join(format!(
        "wt-export-db-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("work-time.db");
    let mut e = Engine::open(&path, t0).unwrap();
    let raw = Connection::open(&path).unwrap();
    let spec = e.task_create(t0, "Write spec, \"v2\"", Some(2)).unwrap();
    let formula = e.task_create(t0, "=HYPERLINK(\"x\")", None).unwrap();
    let gone = e.task_create(t0, "Secret plan", None).unwrap();
    e.task_create(t0, "Plan 🚀 sprint\nnotes", None).unwrap();

    let deadline = full_focus(&mut e, t0, Some(spec.clone()));
    run(&mut e, deadline + 1_000, deadline + 7 * MIN);
    e.start_break(deadline + 7 * MIN).unwrap();
    let gap = e
        .snapshot(deadline + 7 * MIN)
        .unwrap()
        .gap_edit
        .unwrap()
        .gap_id;
    e.set_extra_focus(&gap, 7).unwrap();
    run(&mut e, deadline + 7 * MIN, deadline + 13 * MIN);
    e.task_set_done(deadline + 13 * MIN, &spec, true).unwrap();

    let p = at(14, 13, 0);
    e.start_focus(p, Some(formula.clone())).unwrap();
    run(&mut e, p, p + 12 * MIN);
    e.finish(p + 12 * MIN).unwrap();

    let g = at(15, 10, 0);
    full_focus(&mut e, g, Some(gone.clone()));
    e.finish(g + 26 * MIN).ok();
    raw.execute("UPDATE tasks SET deleted = 1 WHERE id = ?1", [&gone])
        .unwrap();

    let night = at(16, 23, 50);
    full_focus(&mut e, night, None);
    e.finish(night + 26 * MIN).ok();
    let w = at(17, 1, 0);
    e.water_log(w, WaterKind::Drank, None).unwrap();
    e.water_log(w + MIN, WaterKind::Drank, None).unwrap();

    let days = (14..=22).map(|d| format!("2026-12-{d}")).collect();
    (e, at(22, 12, 0), days, raw)
}

#[test]
fn json_days_match_history_for_every_day() {
    let (e, now, days, _raw) = worked();
    let out = e.export(ExportFormat::Json, now).unwrap();
    assert!(out.file_name.starts_with("work-time-") && out.file_name.ends_with(".json"));
    let v: serde_json::Value = serde_json::from_slice(&out.bytes).unwrap();
    for day in &days {
        let h = e.history(day, now).unwrap().selected;
        let x = v["days"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["date"] == day.as_str());
        let (focus, brk, partial, pomos) = x.map_or((0, 0, 0, 0), |d| {
            (
                d["focusMs"].as_i64().unwrap(),
                d["breakMs"].as_i64().unwrap(),
                d["partialMs"].as_i64().unwrap(),
                d["pomodoros"].as_i64().unwrap(),
            )
        });
        assert_eq!(
            (focus, brk, partial, pomos),
            (h.focus_ms, h.break_ms, h.partial_ms, h.pomodoros),
            "{day}"
        );
    }
    let listed = v["days"].as_array().unwrap();
    let sum = |k: &str| listed.iter().map(|d| d[k].as_i64().unwrap()).sum::<i64>();
    assert_eq!(listed.len(), 4, "{listed:?}");
    assert_eq!(sum("pomodoros"), 3);
    assert!(sum("partialMs") > 0 && sum("breakMs") > 0);
    assert_eq!(
        listed[0]["focusMs"].as_i64().unwrap(),
        25 * MIN + 7 * MIN + 12 * MIN,
        "full focus + extra focus + partial on the first day"
    );
    assert_eq!(
        v["tasks"].as_array().unwrap().len(),
        3,
        "deleted to-dos are left out"
    );
    assert_eq!(v["waterLogs"].as_array().unwrap().len(), 2);
}

#[test]
fn csv_rows_add_up_to_history_and_are_safe_in_a_spreadsheet() {
    let (e, now, days, _raw) = worked();
    let out = e.export(ExportFormat::Csv, now).unwrap();
    let text = String::from_utf8(out.bytes).unwrap();
    assert!(
        text.starts_with('\u{feff}'),
        "BOM so spreadsheets read UTF-8"
    );
    let mut rdr = csv_rows(text.trim_start_matches('\u{feff}'));
    let header = rdr.remove(0);
    assert_eq!(
        header,
        vec![
            "date",
            "type",
            "start",
            "end",
            "minutes",
            "outcome",
            "pomodoro",
            "task",
            "category",
            "extra_minutes",
            "device"
        ]
    );
    for day in &days {
        let h = e.history(day, now).unwrap().selected;
        let rows: Vec<_> = rdr.iter().filter(|r| r[0] == *day).collect();
        let focus: f64 = rows
            .iter()
            .filter(|r| r[1] == "focus")
            .map(|r| r[4].parse::<f64>().unwrap())
            .sum();
        let brk: f64 = rows
            .iter()
            .filter(|r| r[1] == "break")
            .map(|r| r[4].parse::<f64>().unwrap())
            .sum();
        let pomos: i64 = rows.iter().map(|r| r[6].parse::<i64>().unwrap()).sum();
        assert!(
            (focus - h.focus_ms as f64 / MIN as f64).abs() < 0.01,
            "{day} focus"
        );
        assert!(
            (brk - h.break_ms as f64 / MIN as f64).abs() < 0.01,
            "{day} break"
        );
        assert_eq!(pomos, h.pomodoros, "{day} pomodoros");
    }
    let tasks: Vec<&str> = rdr.iter().map(|r| r[7].as_str()).collect();
    assert!(tasks.contains(&"Write spec, \"v2\""));
    assert!(
        tasks.contains(&"'=HYPERLINK(\"x\")"),
        "formula is neutralised: {tasks:?}"
    );
    assert!(
        !tasks.contains(&"Secret plan"),
        "a deleted to-do's title isn't exported"
    );
}

#[test]
fn exports_carry_no_ids_of_the_account_or_this_computer() {
    let (e, now, _, raw) = worked();
    let device: String = raw
        .query_row("SELECT value FROM meta WHERE key = 'device_id'", [], |r| {
            r.get(0)
        })
        .unwrap();
    raw.execute_batch(
        "UPDATE sync_state SET account_id = 'user_ana_secret';
             INSERT OR REPLACE INTO meta (key, value) VALUES ('sync_epoch', '7');",
    )
    .unwrap();
    for f in [ExportFormat::Csv, ExportFormat::Json] {
        let text = String::from_utf8(e.export(f, now).unwrap().bytes).unwrap();
        for secret in [device.as_str(), "user_ana_secret", "Secret plan", "token"] {
            assert!(!text.contains(secret), "{secret} leaked");
        }
    }
}

#[test]
fn an_empty_profile_exports_headers_and_empty_lists() {
    let e = Engine::open_in_memory(at(14, 9, 0)).unwrap();
    let csv = String::from_utf8(e.export(ExportFormat::Csv, at(14, 9, 0)).unwrap().bytes).unwrap();
    assert_eq!(csv.lines().count(), 1);
    let v: serde_json::Value =
        serde_json::from_slice(&e.export(ExportFormat::Json, at(14, 9, 0)).unwrap().bytes).unwrap();
    assert_eq!(v["sessions"], serde_json::json!([]));
    assert_eq!(v["days"], serde_json::json!([]));
}

#[test]
fn saving_never_overwrites_an_earlier_export() {
    let dir = std::env::temp_dir().join(format!("wt-export-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let e = Engine::open_in_memory(at(14, 9, 0)).unwrap();
    let out = e.export(ExportFormat::Csv, at(14, 9, 0)).unwrap();
    let a = save(&dir, &out).unwrap();
    let b = save(&dir, &out).unwrap();
    assert_ne!(a, b);
    assert!(b.file_name().unwrap().to_string_lossy().contains("(2)"));
    assert_eq!(
        std::fs::read_dir(&dir).unwrap().count(),
        2,
        "no temp files left"
    );
    assert!(save(&dir.join("missing"), &out).is_err());
}

/// NAU-154 round 1 (M4): the minutes column adds up to the day's total exactly, so a
/// spreadsheet never shows 0.99 for a minute of work.
#[test]
fn csv_minutes_add_up_exactly_to_the_day_total() {
    let t0 = at(14, 9, 0);
    let mut e = Engine::open_in_memory(t0).unwrap();
    for i in 0..3 {
        let start = t0 + i * 60_000;
        e.start_focus(start, None).unwrap();
        run(&mut e, start, start + 20_000);
        e.finish(start + 20_000).unwrap();
    }
    let text = String::from_utf8(e.export(ExportFormat::Csv, t0).unwrap().bytes).unwrap();
    let rows = csv_rows(text.trim_start_matches('\u{feff}'));
    let minutes: f64 = rows
        .iter()
        .skip(1)
        .filter(|r| r[1] == "focus")
        .map(|r| r[4].parse::<f64>().unwrap())
        .sum();
    assert_eq!(format!("{minutes:.2}"), "1.00", "{rows:?}");
}

/// NAU-154 round 1 (M3): saving only ever touches files this call created.
#[test]
fn saving_never_touches_a_file_it_did_not_create() {
    let dir = std::env::temp_dir().join(format!("wt-export-decoy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let e = Engine::open_in_memory(at(14, 9, 0)).unwrap();
    let out = e.export(ExportFormat::Csv, at(14, 9, 0)).unwrap();

    let decoy = dir.join(format!(".{}.part", out.file_name));
    std::fs::write(&decoy, "precious").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&decoy, dir.join(format!(".{}.part.link", out.file_name))).unwrap();

    let saved = save(&dir, &out).unwrap();
    assert_eq!(
        std::fs::read_to_string(&decoy).unwrap(),
        "precious",
        "a file this call didn't create is left alone"
    );
    assert_eq!(std::fs::read(&saved).unwrap(), out.bytes);
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|f| f.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let expected: Vec<String> = {
        let mut v = vec![out.file_name.clone(), format!(".{}.part", out.file_name)];
        #[cfg(unix)]
        v.push(format!(".{}.part.link", out.file_name));
        v.sort();
        v
    };
    assert_eq!(names, expected, "no temporary file is left behind");
}

/// NAU-154 round 1 (Low): the JSON states the time zone the days were cut in and the whole
/// minutes of each day's partial work.
#[test]
fn json_states_the_time_zone_and_each_days_partial_minutes() {
    let (e, now, days, _raw) = worked();
    let v: serde_json::Value =
        serde_json::from_slice(&e.export(ExportFormat::Json, now).unwrap().bytes).unwrap();
    let offset = Local
        .timestamp_millis_opt(now)
        .earliest()
        .unwrap()
        .offset()
        .local_minus_utc()
        / 60;
    assert_eq!(v["timeZoneOffsetMinutes"].as_i64(), Some(i64::from(offset)));
    for day in &days {
        let h = e.history(day, now).unwrap().selected;
        let partial = v["days"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["date"] == day.as_str())
            .map_or(0, |d| d["partialMinutes"].as_i64().unwrap());
        assert_eq!(partial, h.partial_ms / 60_000, "{day}");
    }
}

/// NAU-154 round 1 (Low): a large profile exports quickly; the ledger only looks at the items
/// that touch each day.
#[test]
fn a_large_profile_exports_in_under_two_seconds() {
    let dir = std::env::temp_dir().join(format!("wt-export-big-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("work-time.db");
    let t0 = at(1, 9, 0);
    let e = Engine::open(&path, t0).unwrap();
    let raw = Connection::open(&path).unwrap();
    let device: String = raw
        .query_row("SELECT value FROM meta WHERE key = 'device_id'", [], |r| {
            r.get(0)
        })
        .unwrap();
    for i in 0..5_000i64 {
        let day = i % 200;
        let start = t0 + day * 86_400_000 + (i / 200) * 30 * MIN;
        let id = format!("s{i}");
        raw.execute(
            "INSERT INTO sessions (id, device_id, category, started_at, ended_at, outcome)
             VALUES (?1, ?2, 'General', ?3, ?4, 'partial')",
            rusqlite::params![id, device, start, start + 20 * MIN],
        )
        .unwrap();
        raw.execute(
            "INSERT INTO segments (session_id, task_id, start, end) VALUES (?1, NULL, ?2, ?3)",
            rusqlite::params![id, start, start + 20 * MIN],
        )
        .unwrap();
    }
    drop(raw);

    let started = std::time::Instant::now();
    let json = e.export(ExportFormat::Json, t0).unwrap();
    let csv = e.export(ExportFormat::Csv, t0).unwrap();
    let took = started.elapsed();
    println!(
        "5,000 sessions over 200 days: JSON + CSV in {:?} ({} and {} bytes)",
        took,
        json.bytes.len(),
        csv.bytes.len()
    );
    assert!(took < std::time::Duration::from_secs(2), "took {took:?}");
    let rows = csv_rows(
        String::from_utf8(csv.bytes)
            .unwrap()
            .trim_start_matches('\u{feff}'),
    );
    assert_eq!(rows.len(), 5_001, "one row per session plus the header");
}

/// A small RFC 4180 reader, enough for the export's own output.
fn csv_rows(text: &str) -> Vec<Vec<String>> {
    let mut rows = vec![];
    let mut row = vec![];
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (quoted, c) {
            (true, '"') if chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            (true, '"') => quoted = false,
            (true, c) => cell.push(c),
            (false, '"') => quoted = true,
            (false, ',') => row.push(std::mem::take(&mut cell)),
            (false, '\r') => {}
            (false, '\n') => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            (false, c) => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
}

/// A profile database on disk with a second connection to it, so a test can do what another
/// computer's sync would do (a tombstone) without going through the network.
fn file_engine(name: &str, now: i64) -> (Engine, Connection, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("wt-export-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("work-time.db");
    let e = Engine::open(&path, now).unwrap();
    let raw = Connection::open(&path).unwrap();
    (e, raw, dir)
}

/// The to-do is deleted the way a delete from another computer arrives: a tombstone that
/// leaves every segment alone.
fn delete_by_sync(raw: &Connection, id: &str) {
    raw.execute_batch("UPDATE sync_state SET applying = 1 WHERE id = 1")
        .unwrap();
    raw.execute("UPDATE tasks SET deleted = 1 WHERE id = ?1", [id])
        .unwrap();
    raw.execute_batch("UPDATE sync_state SET applying = 0 WHERE id = 1")
        .unwrap();
}

/// SESS-18 final, AC3: the computer that made a link still holds the deleted to-do's id in
/// its segments after the delete arrives from another computer. Neither the id nor the title
/// may reach an export; the minutes, the Pomodoro and the category stay.
#[test]
fn a_deleted_to_dos_id_and_title_never_reach_the_export() {
    let t0 = at(14, 9, 0);
    let (mut e, raw, _dir) = file_engine("deleted-link", t0);
    let doomed = e.task_create(t0, "Secret plan", None).unwrap();
    let deadline = full_focus(&mut e, t0, None);
    let now = deadline + MIN;
    let session = e.history("2026-12-14", now).unwrap().selected.entries[0]
        .id
        .clone();
    e.link_session(&session, Some(&doomed)).unwrap();
    e.set_session_category(&session, "Study").unwrap();
    let linked = e.history("2026-12-14", now).unwrap().selected;
    assert_eq!(linked.entries[0].task_title.as_deref(), Some("Secret plan"));

    delete_by_sync(&raw, &doomed);
    let held: i64 = raw
        .query_row(
            "SELECT COUNT(*) FROM segments WHERE task_id = ?1",
            [&doomed],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(held, 1, "the linking computer still holds the deleted id");

    let after = e.history("2026-12-14", now).unwrap().selected;
    assert_eq!(
        (
            after.entries[0].task_id.clone(),
            after.entries[0].task_title.clone()
        ),
        (None, None),
        "History reads the session as untitled"
    );
    assert_eq!(
        (after.focus_ms, after.pomodoros),
        (linked.focus_ms, linked.pomodoros),
        "the minutes and the Pomodoro stay"
    );

    let csv = String::from_utf8(e.export(ExportFormat::Csv, now).unwrap().bytes).unwrap();
    let json = String::from_utf8(e.export(ExportFormat::Json, now).unwrap().bytes).unwrap();
    for text in [&csv, &json] {
        assert!(
            !text.contains(doomed.as_str()),
            "the deleted to-do's id leaked:\n{text}"
        );
        assert!(
            !text.contains("Secret plan"),
            "the deleted to-do's title leaked:\n{text}"
        );
    }
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["tasks"].as_array().unwrap().len(), 0);
    assert_eq!(v["sessions"][0]["task"], serde_json::Value::Null);
    assert_eq!(
        v["sessions"][0]["segments"][0]["taskId"],
        serde_json::Value::Null
    );
    assert_eq!(v["sessions"][0]["category"], "Study");
    assert_eq!(v["days"][0]["focusMs"].as_i64(), Some(25 * MIN));
    assert_eq!(v["days"][0]["pomodoros"].as_i64(), Some(1));
    let rows = csv_rows(csv.trim_start_matches('\u{feff}'));
    assert_eq!(rows[1][7], "", "the CSV row names no to-do");
    assert_eq!(rows[1][8], "Study");
}

/// SESS-18 final, AC3: after extra-focus, link, relink, category and delete edits, the export
/// still adds up to History, its category column matches History's "By category", every
/// session sits under its latest to-do, and the extra focus is counted once.
#[test]
fn an_export_after_history_edits_matches_history() {
    use std::collections::BTreeMap;

    let t0 = at(14, 9, 0);
    let (mut e, raw, _dir) = file_engine("history-edits", t0);
    let spec = e.task_create(t0, "Write spec", None).unwrap();
    let bug = e.task_create(t0, "Fix login bug", None).unwrap();
    let doomed = e.task_create(t0, "Secret plan", None).unwrap();

    // 09:00 untitled; a 7-minute gap; extra focus 5, then 7; a full break.
    let deadline = full_focus(&mut e, t0, None);
    run(&mut e, deadline + 1_000, deadline + 7 * MIN);
    e.start_break(deadline + 7 * MIN).unwrap();
    let gap = e
        .snapshot(deadline + 7 * MIN)
        .unwrap()
        .gap_edit
        .unwrap()
        .gap_id;
    e.set_extra_focus(&gap, 5).unwrap();
    e.set_extra_focus(&gap, 7).unwrap();
    run(&mut e, deadline + 7 * MIN, deadline + 13 * MIN);
    // 11:00 on "Fix login bug", the default category.
    let t1 = at(14, 11, 0);
    full_focus(&mut e, t1, Some(bug.clone()));
    // 13:00 untitled.
    let t2 = at(14, 13, 0);
    full_focus(&mut e, t2, None);
    // 15:00 twelve minutes on "Write spec", stopped early.
    let t3 = at(14, 15, 0);
    e.start_focus(t3, Some(spec.clone())).unwrap();
    run(&mut e, t3, t3 + 12 * MIN);
    e.finish(t3 + 12 * MIN).unwrap();
    let now = t3 + 20 * MIN;

    let day = |e: &Engine| e.history("2026-12-14", now).unwrap().selected;
    let started = |d: &work_time_core::model::DayHistory, at: i64| {
        d.entries
            .iter()
            .find(|x| x.kind == "focus" && x.start_ms == at)
            .unwrap()
            .id
            .clone()
    };
    let d = day(&e);
    let (s1, s3, s4) = (started(&d, t0), started(&d, t2), started(&d, t3));

    // The edits a person makes from History, then a delete that arrives from another computer.
    e.link_session(&s1, Some(&spec)).unwrap();
    e.set_session_category(&s1, "Study").unwrap();
    e.link_session(&s3, Some(&doomed)).unwrap();
    e.set_session_category(&s3, "Deep work").unwrap();
    e.set_session_category(&s4, "Study").unwrap();
    delete_by_sync(&raw, &doomed);

    let h = day(&e);
    assert_eq!(
        (h.focus_ms, h.break_ms, h.partial_ms, h.pomodoros),
        (94 * MIN, 5 * MIN, 12 * MIN, 3),
        "25 + 7 extra focus, 25, 25 and a 12-minute partial"
    );
    let mut expected: BTreeMap<(String, String), f64> = h
        .categories
        .iter()
        .map(|c| {
            (
                (c.name.clone(), c.kind.to_string()),
                c.ms as f64 / MIN as f64,
            )
        })
        .collect();
    assert_eq!(
        expected.len(),
        4,
        "Study, Deep work, General and the Break row: {:?}",
        h.categories
    );
    assert_eq!(
        expected.remove(&("Study".into(), "focus".into())),
        Some(44.0)
    );
    assert_eq!(
        expected.remove(&("Deep work".into(), "focus".into())),
        Some(25.0)
    );
    assert_eq!(
        expected.remove(&("General".into(), "focus".into())),
        Some(25.0)
    );
    assert_eq!(
        expected.remove(&("Break".into(), "break".into())),
        Some(5.0)
    );

    // CSV: the day's totals, and the same totals by category.
    let csv_text = String::from_utf8(e.export(ExportFormat::Csv, now).unwrap().bytes).unwrap();
    assert!(!csv_text.contains("Secret plan"));
    assert!(!csv_text.contains(doomed.as_str()));
    let mut rows = csv_rows(csv_text.trim_start_matches('\u{feff}'));
    let header = rows.remove(0);
    let col = |name: &str| header.iter().position(|h| h == name).unwrap();
    let (c_type, c_min, c_pomo, c_task, c_cat) = (
        col("type"),
        col("minutes"),
        col("pomodoro"),
        col("task"),
        col("category"),
    );
    let minutes = |kind: &str| -> f64 {
        rows.iter()
            .filter(|r| r[c_type] == kind)
            .map(|r| r[c_min].parse::<f64>().unwrap())
            .sum()
    };
    assert_eq!(format!("{:.2}", minutes("focus")), "94.00");
    assert_eq!(format!("{:.2}", minutes("break")), "5.00");
    assert_eq!(
        rows.iter()
            .map(|r| r[c_pomo].parse::<i64>().unwrap())
            .sum::<i64>(),
        3
    );
    let mut by_cat: BTreeMap<(String, String), f64> = BTreeMap::new();
    for r in &rows {
        *by_cat
            .entry((r[c_cat].clone(), r[c_type].clone()))
            .or_default() += r[c_min].parse::<f64>().unwrap();
    }
    for c in &h.categories {
        let got = by_cat
            .get(&(c.name.clone(), c.kind.to_string()))
            .copied()
            .unwrap_or(0.0);
        assert_eq!(
            format!("{got:.2}"),
            format!("{:.2}", c.ms as f64 / MIN as f64),
            "CSV minutes for {} ({})",
            c.name,
            c.kind
        );
    }
    assert_eq!(by_cat.len(), h.categories.len(), "{by_cat:?}");
    let mut named: Vec<(&str, &str)> = rows
        .iter()
        .filter(|r| r[c_type] == "focus")
        .map(|r| (r[c_task].as_str(), r[c_cat].as_str()))
        .collect();
    named.sort();
    assert_eq!(
        named,
        vec![
            ("", "Deep work"),
            ("Fix login bug", "General"),
            ("Write spec", "Study"),
            ("Write spec", "Study"),
        ],
        "one row per session, under its own to-do and category"
    );

    // JSON: the same day, one session per History entry with its category, to-do and extra focus.
    let json_text = String::from_utf8(e.export(ExportFormat::Json, now).unwrap().bytes).unwrap();
    assert!(!json_text.contains("Secret plan"));
    assert!(!json_text.contains(doomed.as_str()));
    let v: serde_json::Value = serde_json::from_str(&json_text).unwrap();
    let d0 = v["days"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["date"] == "2026-12-14")
        .unwrap();
    assert_eq!(
        (
            d0["focusMs"].as_i64(),
            d0["breakMs"].as_i64(),
            d0["partialMs"].as_i64(),
            d0["pomodoros"].as_i64()
        ),
        (
            Some(h.focus_ms),
            Some(h.break_ms),
            Some(h.partial_ms),
            Some(h.pomodoros)
        )
    );
    let sessions = v["sessions"].as_array().unwrap();
    assert_eq!(sessions.len(), 4);
    let mut json_cat: BTreeMap<String, i64> = BTreeMap::new();
    for entry in h.entries.iter().filter(|x| x.kind == "focus") {
        let s = sessions
            .iter()
            .find(|s| s["id"] == entry.id.as_str())
            .expect("every History focus is exported");
        assert_eq!(s["category"], entry.category.as_str());
        assert_eq!(s["task"].as_str(), entry.task_title.as_deref());
        assert_eq!(s["focusMs"].as_i64(), Some(entry.counted_ms));
        assert_eq!(s["extraMinutes"].as_i64(), Some(entry.extra_min));
        *json_cat.entry(entry.category.clone()).or_default() += s["focusMs"].as_i64().unwrap();
    }
    for c in h.categories.iter().filter(|c| c.kind == "focus") {
        assert_eq!(json_cat.get(&c.name), Some(&c.ms), "{}", c.name);
    }
    assert_eq!(json_cat.len(), 3);
    let s1_json = sessions.iter().find(|s| s["id"] == s1.as_str()).unwrap();
    assert!(
        s1_json["segments"]
            .as_array()
            .unwrap()
            .iter()
            .all(|g| g["taskId"].as_str() == Some(spec.as_str())),
        "every segment of the linked session names its to-do"
    );
    assert_eq!(s1_json["extraMinutes"].as_i64(), Some(7), "counted once");
    assert_eq!(v["tasks"].as_array().unwrap().len(), 2);
    fn effort(e: &Engine, id: &str) -> (i64, i64, i64) {
        let t = e.tasks().unwrap().into_iter().find(|t| t.id == id).unwrap();
        (t.pomodoros, t.focus_ms, t.partial_ms)
    }
    assert_eq!(effort(&e, &spec), (1, 44 * MIN, 12 * MIN));
    assert_eq!(effort(&e, &bug), (1, 25 * MIN, 0));

    // Relinking from History moves the session to its latest to-do in every surface.
    e.link_session(&s1, Some(&bug)).unwrap();
    let h2 = day(&e);
    assert_eq!(
        (h2.focus_ms, h2.break_ms, h2.partial_ms, h2.pomodoros),
        (h.focus_ms, h.break_ms, h.partial_ms, h.pomodoros),
        "relinking never changes the day"
    );
    assert_eq!(
        h2.entries
            .iter()
            .find(|x| x.id == s1)
            .unwrap()
            .task_title
            .as_deref(),
        Some("Fix login bug")
    );
    assert_eq!(effort(&e, &bug), (2, 57 * MIN, 0));
    assert_eq!(effort(&e, &spec), (0, 12 * MIN, 12 * MIN));
    let csv_text = String::from_utf8(e.export(ExportFormat::Csv, now).unwrap().bytes).unwrap();
    let mut rows = csv_rows(csv_text.trim_start_matches('\u{feff}'));
    rows.remove(0);
    let mut named: Vec<(&str, &str)> = rows
        .iter()
        .filter(|r| r[c_type] == "focus")
        .map(|r| (r[c_task].as_str(), r[c_cat].as_str()))
        .collect();
    named.sort();
    assert_eq!(
        named,
        vec![
            ("", "Deep work"),
            ("Fix login bug", "General"),
            ("Fix login bug", "Study"),
            ("Write spec", "Study"),
        ]
    );
    let v: serde_json::Value =
        serde_json::from_slice(&e.export(ExportFormat::Json, now).unwrap().bytes).unwrap();
    let s1_json = v["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == s1.as_str())
        .unwrap();
    assert_eq!(s1_json["task"], "Fix login bug");
    assert!(
        s1_json["segments"]
            .as_array()
            .unwrap()
            .iter()
            .all(|g| g["taskId"].as_str() == Some(bug.as_str())),
        "no segment still names the earlier to-do"
    );
    assert_eq!(v["days"][0]["focusMs"].as_i64(), Some(94 * MIN));
}

// --- NAU-154 correction: a focus that switched to-do mid-run is exported per to-do. ---
//
// The contract is Today's per-to-do effort (US-104/112): a to-do's focus is the time of its own
// segments plus the extra focus of a completed focus that finished on it, and a Pomodoro is
// credited once, to the to-do the focus finished on. The export must say the same.

/// The CSV export's data rows and its header, so a test can look a column up by name.
fn exported_csv(e: &Engine, now: i64) -> (Vec<String>, Vec<Vec<String>>) {
    let text = String::from_utf8(e.export(ExportFormat::Csv, now).unwrap().bytes).unwrap();
    let mut rows = csv_rows(text.trim_start_matches('\u{feff}'));
    let header = rows.remove(0);
    (header, rows)
}

fn column(header: &[String], name: &str) -> usize {
    header
        .iter()
        .position(|h| h == name)
        .unwrap_or_else(|| panic!("no {name} column in {header:?}"))
}

/// The focus rows of one day, as (start, end, minutes, outcome, pomodoro, task, extra).
fn focus_rows<'a>(
    rows: &'a [Vec<String>],
    header: &[String],
    day: &str,
) -> Vec<(
    &'a str,
    &'a str,
    &'a str,
    &'a str,
    &'a str,
    &'a str,
    &'a str,
)> {
    let (c_date, c_type) = (column(header, "date"), column(header, "type"));
    let (c_start, c_end) = (column(header, "start"), column(header, "end"));
    let (c_min, c_outcome, c_pomo) = (
        column(header, "minutes"),
        column(header, "outcome"),
        column(header, "pomodoro"),
    );
    let (c_task, c_extra) = (column(header, "task"), column(header, "extra_minutes"));
    rows.iter()
        .filter(|r| r[c_date] == day && r[c_type] == "focus")
        .map(|r| {
            (
                r[c_start].as_str(),
                r[c_end].as_str(),
                r[c_min].as_str(),
                r[c_outcome].as_str(),
                r[c_pomo].as_str(),
                r[c_task].as_str(),
                r[c_extra].as_str(),
            )
        })
        .collect()
}

/// NAU-154 correction, scenario 1: a completed focus that ran 10 minutes on one to-do and then
/// 15 on another exports a row for each, and the Pomodoro and the extra focus sit on the to-do
/// the focus finished on.
#[test]
fn csv_gives_each_to_do_of_a_split_focus_its_own_row() {
    let t0 = at(14, 9, 0);
    let mut e = Engine::open_in_memory(t0).unwrap();
    let spec = e.task_create(t0, "Write spec", None).unwrap();
    let review = e.task_create(t0, "Review PR", None).unwrap();

    e.start_focus(t0, Some(spec.clone())).unwrap();
    run(&mut e, t0, t0 + 10 * MIN);
    e.link_run(t0 + 10 * MIN, review.clone()).unwrap();
    let deadline = t0 + 25 * MIN;
    run(&mut e, t0 + 10 * MIN, deadline + 1_000);
    run(&mut e, deadline + 1_000, deadline + 7 * MIN);
    e.start_break(deadline + 7 * MIN).unwrap();
    let gap = e
        .snapshot(deadline + 7 * MIN)
        .unwrap()
        .gap_edit
        .unwrap()
        .gap_id;
    e.set_extra_focus(&gap, 7).unwrap();
    run(&mut e, deadline + 7 * MIN, deadline + 13 * MIN);
    let now = deadline + 13 * MIN;

    let h = e.history("2026-12-14", now).unwrap().selected;
    assert_eq!(
        (h.focus_ms, h.pomodoros),
        (32 * MIN, 1),
        "25 minutes of focus and 7 of extra focus, one Pomodoro"
    );

    let (header, rows) = exported_csv(&e, now);
    let focus = focus_rows(&rows, &header, "2026-12-14");
    assert_eq!(
        focus,
        vec![
            (
                "2026-12-14 09:00:00",
                "2026-12-14 09:10:00",
                "10.00",
                "completed",
                "0",
                "Write spec",
                "0",
            ),
            (
                "2026-12-14 09:10:00",
                "2026-12-14 09:25:00",
                "22.00",
                "completed",
                "1",
                "Review PR",
                "7",
            ),
        ],
        "{rows:?}"
    );
    let total: f64 = focus.iter().map(|r| r.2.parse::<f64>().unwrap()).sum();
    assert_eq!(
        format!("{total:.2}"),
        format!("{:.2}", h.focus_ms as f64 / MIN as f64),
        "the day's rows still add up to History"
    );
}

/// NAU-154 correction, scenario 2: the parts of a split focus whose to-dos were deleted read
/// untitled and merge into one row; neither the deleted titles nor their ids reach an export.
#[test]
fn csv_merges_the_deleted_parts_of_a_split_focus_into_one_untitled_row() {
    let t0 = at(14, 9, 0);
    let (mut e, raw, _dir) = file_engine("split-deleted", t0);
    let draft = e.task_create(t0, "Draft notes", None).unwrap();
    let doomed = e.task_create(t0, "Secret plan", None).unwrap();
    let ship = e.task_create(t0, "Ship it", None).unwrap();

    e.start_focus(t0, Some(draft.clone())).unwrap();
    run(&mut e, t0, t0 + 5 * MIN);
    e.link_run(t0 + 5 * MIN, doomed.clone()).unwrap();
    run(&mut e, t0 + 5 * MIN, t0 + 10 * MIN);
    e.link_run(t0 + 10 * MIN, ship.clone()).unwrap();
    run(&mut e, t0 + 10 * MIN, t0 + 20 * MIN);
    e.finish(t0 + 20 * MIN).unwrap();
    let now = t0 + 20 * MIN;

    e.task_delete(&draft).unwrap();
    delete_by_sync(&raw, &doomed);

    let h = e.history("2026-12-14", now).unwrap().selected;
    assert_eq!(
        (h.focus_ms, h.partial_ms, h.pomodoros),
        (20 * MIN, 20 * MIN, 0)
    );

    let csv = String::from_utf8(e.export(ExportFormat::Csv, now).unwrap().bytes).unwrap();
    let json = String::from_utf8(e.export(ExportFormat::Json, now).unwrap().bytes).unwrap();
    for text in [&csv, &json] {
        for secret in [
            draft.as_str(),
            doomed.as_str(),
            "Draft notes",
            "Secret plan",
        ] {
            assert!(!text.contains(secret), "{secret} leaked:\n{text}");
        }
    }

    let (header, rows) = exported_csv(&e, now);
    let focus = focus_rows(&rows, &header, "2026-12-14");
    assert_eq!(
        focus,
        vec![
            (
                "2026-12-14 09:00:00",
                "2026-12-14 09:10:00",
                "10.00",
                "partial",
                "0",
                "",
                "0",
            ),
            (
                "2026-12-14 09:10:00",
                "2026-12-14 09:20:00",
                "10.00",
                "partial",
                "0",
                "Ship it",
                "0",
            ),
        ],
        "both deleted parts read untitled, as one row: {rows:?}"
    );

    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(
        v["sessions"][0]["taskTime"],
        serde_json::json!([
            { "taskId": null, "task": null, "focusMs": 10 * MIN },
            { "taskId": ship.as_str(), "task": "Ship it", "focusMs": 10 * MIN },
        ]),
        "the JSON groups the deleted parts the same way"
    );
}

/// NAU-154 correction, scenario 3: a split focus that crosses midnight is cut per day and per
/// to-do, each day still adds up to History, and the Pomodoro sits on the credit to-do's row on
/// the credit day only.
#[test]
fn csv_clips_a_split_focus_that_crosses_midnight_per_day_and_per_to_do() {
    let t0 = at(14, 23, 40);
    let mut e = Engine::open_in_memory(t0).unwrap();
    let spec = e.task_create(t0, "Write spec", None).unwrap();
    let review = e.task_create(t0, "Review PR", None).unwrap();

    e.start_focus(t0, Some(spec.clone())).unwrap();
    run(&mut e, t0, t0 + 10 * MIN);
    e.link_run(t0 + 10 * MIN, review.clone()).unwrap();
    let deadline = t0 + 25 * MIN;
    run(&mut e, t0 + 10 * MIN, deadline + 1_000);
    let now = deadline + 1_000;

    let h14 = e.history("2026-12-14", now).unwrap().selected;
    let h15 = e.history("2026-12-15", now).unwrap().selected;
    assert_eq!((h14.focus_ms, h14.pomodoros), (20 * MIN, 0));
    assert_eq!((h15.focus_ms, h15.pomodoros), (5 * MIN, 1));

    let (header, rows) = exported_csv(&e, now);
    let focus14 = focus_rows(&rows, &header, "2026-12-14");
    assert_eq!(
        focus14,
        vec![
            (
                "2026-12-14 23:40:00",
                "2026-12-14 23:50:00",
                "10.00",
                "completed",
                "0",
                "Write spec",
                "0",
            ),
            (
                "2026-12-14 23:50:00",
                "2026-12-15 00:00:00",
                "10.00",
                "completed",
                "0",
                "Review PR",
                "0",
            ),
        ],
        "{rows:?}"
    );
    let focus15 = focus_rows(&rows, &header, "2026-12-15");
    assert_eq!(
        focus15,
        vec![(
            "2026-12-15 00:00:00",
            "2026-12-15 00:05:00",
            "5.00",
            "completed",
            "1",
            "Review PR",
            "0",
        )],
        "{rows:?}"
    );
    for (day, h) in [("2026-12-14", &h14), ("2026-12-15", &h15)] {
        let focus = focus_rows(&rows, &header, day);
        let minutes: f64 = focus.iter().map(|r| r.2.parse::<f64>().unwrap()).sum();
        let pomodoros: i64 = focus.iter().map(|r| r.4.parse::<i64>().unwrap()).sum();
        assert_eq!(
            format!("{minutes:.2}"),
            format!("{:.2}", h.focus_ms as f64 / MIN as f64),
            "{day} focus"
        );
        assert_eq!(pomodoros, h.pomodoros, "{day} pomodoros");
    }
}

/// NAU-154 correction, scenario 3: a split focus that finishes exactly at midnight still gets
/// its zero-minute Pomodoro row on the credit day, under the to-do it finished on.
#[test]
fn csv_keeps_the_zero_minute_pomodoro_row_of_a_split_focus() {
    let deadline = at(17, 0, 0);
    let t0 = deadline - 25 * MIN;
    let mut e = Engine::open_in_memory(t0).unwrap();
    let spec = e.task_create(t0, "Write spec", None).unwrap();
    let review = e.task_create(t0, "Review PR", None).unwrap();

    e.start_focus(t0, Some(spec.clone())).unwrap();
    run(&mut e, t0, t0 + 10 * MIN);
    e.link_run(t0 + 10 * MIN, review.clone()).unwrap();
    run(&mut e, t0 + 10 * MIN, deadline + 1_000);
    let now = deadline + 1_000;

    let h16 = e.history("2026-12-16", now).unwrap().selected;
    let h17 = e.history("2026-12-17", now).unwrap().selected;
    assert_eq!((h16.focus_ms, h16.pomodoros), (25 * MIN, 0));
    assert_eq!((h17.focus_ms, h17.pomodoros), (0, 1));

    let (header, rows) = exported_csv(&e, now);
    let focus16 = focus_rows(&rows, &header, "2026-12-16");
    assert_eq!(
        focus16.iter().map(|r| (r.2, r.4, r.5)).collect::<Vec<_>>(),
        vec![("10.00", "0", "Write spec"), ("15.00", "0", "Review PR")],
        "{rows:?}"
    );
    let focus17 = focus_rows(&rows, &header, "2026-12-17");
    assert_eq!(
        focus17.iter().map(|r| (r.2, r.4, r.5)).collect::<Vec<_>>(),
        vec![("0.00", "1", "Review PR")],
        "the credit day holds no time, so the Pomodoro gets its own row: {rows:?}"
    );
}

/// NAU-154 correction, scenario 4: a partial focus that switched to-do exports a row for each
/// to-do, and no Pomodoro.
#[test]
fn csv_splits_a_partial_focus_by_to_do() {
    let t0 = at(14, 15, 0);
    let mut e = Engine::open_in_memory(t0).unwrap();
    let spec = e.task_create(t0, "Write spec", None).unwrap();
    let review = e.task_create(t0, "Review PR", None).unwrap();

    e.start_focus(t0, Some(spec.clone())).unwrap();
    run(&mut e, t0, t0 + 6 * MIN);
    e.link_run(t0 + 6 * MIN, review.clone()).unwrap();
    run(&mut e, t0 + 6 * MIN, t0 + 10 * MIN);
    e.finish(t0 + 10 * MIN).unwrap();
    let now = t0 + 10 * MIN;

    let h = e.history("2026-12-14", now).unwrap().selected;
    assert_eq!(
        (h.focus_ms, h.partial_ms, h.pomodoros),
        (10 * MIN, 10 * MIN, 0)
    );

    let (header, rows) = exported_csv(&e, now);
    let focus = focus_rows(&rows, &header, "2026-12-14");
    assert_eq!(
        focus,
        vec![
            (
                "2026-12-14 15:00:00",
                "2026-12-14 15:06:00",
                "6.00",
                "partial",
                "0",
                "Write spec",
                "0",
            ),
            (
                "2026-12-14 15:06:00",
                "2026-12-14 15:10:00",
                "4.00",
                "partial",
                "0",
                "Review PR",
                "0",
            ),
        ],
        "{rows:?}"
    );
}

/// NAU-154 correction, scenario 5: over a whole profile, each to-do's CSV minutes and Pomodoros
/// equal the effort Today shows for it.
#[test]
fn csv_minutes_and_pomodoros_per_to_do_equal_todays_effort() {
    let t0 = at(14, 9, 0);
    let mut e = Engine::open_in_memory(t0).unwrap();
    let spec = e.task_create(t0, "Write spec", None).unwrap();
    let review = e.task_create(t0, "Review PR", None).unwrap();
    let doomed = e.task_create(t0, "Secret plan", None).unwrap();

    // The 14th: 10 on "Write spec", 15 on "Review PR", then 7 minutes of extra focus.
    e.start_focus(t0, Some(spec.clone())).unwrap();
    run(&mut e, t0, t0 + 10 * MIN);
    e.link_run(t0 + 10 * MIN, review.clone()).unwrap();
    let deadline = t0 + 25 * MIN;
    run(&mut e, t0 + 10 * MIN, deadline + 1_000);
    run(&mut e, deadline + 1_000, deadline + 7 * MIN);
    e.start_break(deadline + 7 * MIN).unwrap();
    let gap = e
        .snapshot(deadline + 7 * MIN)
        .unwrap()
        .gap_edit
        .unwrap()
        .gap_id;
    e.set_extra_focus(&gap, 7).unwrap();
    run(&mut e, deadline + 7 * MIN, deadline + 13 * MIN);
    // The 14th: a partial focus, 6 on "Review PR" then 4 on "Write spec".
    let p = at(14, 13, 0);
    e.start_focus(p, Some(review.clone())).unwrap();
    run(&mut e, p, p + 6 * MIN);
    e.link_run(p + 6 * MIN, spec.clone()).unwrap();
    run(&mut e, p + 6 * MIN, p + 10 * MIN);
    e.finish(p + 10 * MIN).unwrap();
    // The 15th: a whole focus on "Write spec".
    let d = at(15, 9, 0);
    full_focus(&mut e, d, Some(spec.clone()));
    // The 15th: 5 on "Write spec" then 20 on a to-do that is deleted afterwards.
    let s = at(15, 11, 0);
    e.start_focus(s, Some(spec.clone())).unwrap();
    run(&mut e, s, s + 5 * MIN);
    e.link_run(s + 5 * MIN, doomed.clone()).unwrap();
    run(&mut e, s + 5 * MIN, s + 25 * MIN + 1_000);
    let now = s + 25 * MIN + 1_000;
    e.task_delete(&doomed).unwrap();

    let today: Vec<(String, i64, i64)> = e
        .tasks()
        .unwrap()
        .into_iter()
        .map(|t| (t.title, t.pomodoros, t.focus_ms))
        .collect();
    assert_eq!(
        today,
        vec![
            ("Write spec".to_string(), 1, 44 * MIN),
            ("Review PR".to_string(), 1, 28 * MIN),
        ],
        "10 + 4 + 25 + 5 on Write spec; 15 + 6 + 7 extra on Review PR"
    );

    let (header, rows) = exported_csv(&e, now);
    let c_task = column(&header, "task");
    let c_type = column(&header, "type");
    let c_min = column(&header, "minutes");
    let c_pomo = column(&header, "pomodoro");
    for (title, pomodoros, focus_ms) in &today {
        let mine: Vec<&Vec<String>> = rows
            .iter()
            .filter(|r| r[c_type] == "focus" && r[c_task] == title.as_str())
            .collect();
        let minutes: f64 = mine.iter().map(|r| r[c_min].parse::<f64>().unwrap()).sum();
        let pomos: i64 = mine.iter().map(|r| r[c_pomo].parse::<i64>().unwrap()).sum();
        assert_eq!(
            format!("{minutes:.2}"),
            format!("{:.2}", *focus_ms as f64 / MIN as f64),
            "{title} minutes: {rows:?}"
        );
        assert_eq!(pomos, *pomodoros, "{title} pomodoros: {rows:?}");
    }
}

/// NAU-154 correction, scenario 6: the JSON states each session's time per to-do, and the
/// entries add up to the session's own focus. Its other fields are unchanged.
#[test]
fn json_task_time_lists_each_to_do_of_a_split_focus() {
    let t0 = at(14, 9, 0);
    let (mut e, raw, _dir) = file_engine("split-json", t0);
    let spec = e.task_create(t0, "Write spec", None).unwrap();
    let review = e.task_create(t0, "Review PR", None).unwrap();
    let doomed = e.task_create(t0, "Secret plan", None).unwrap();

    // A completed focus: 10 on "Write spec", 15 on "Review PR", 7 of extra focus.
    e.start_focus(t0, Some(spec.clone())).unwrap();
    run(&mut e, t0, t0 + 10 * MIN);
    e.link_run(t0 + 10 * MIN, review.clone()).unwrap();
    let deadline = t0 + 25 * MIN;
    run(&mut e, t0 + 10 * MIN, deadline + 1_000);
    run(&mut e, deadline + 1_000, deadline + 7 * MIN);
    e.start_break(deadline + 7 * MIN).unwrap();
    let gap = e
        .snapshot(deadline + 7 * MIN)
        .unwrap()
        .gap_edit
        .unwrap()
        .gap_id;
    e.set_extra_focus(&gap, 7).unwrap();
    run(&mut e, deadline + 7 * MIN, deadline + 13 * MIN);
    // A partial focus: 6 on "Review PR" then 4 on a to-do that is deleted afterwards.
    let p = at(14, 13, 0);
    e.start_focus(p, Some(review.clone())).unwrap();
    run(&mut e, p, p + 6 * MIN);
    e.link_run(p + 6 * MIN, doomed.clone()).unwrap();
    run(&mut e, p + 6 * MIN, p + 10 * MIN);
    e.finish(p + 10 * MIN).unwrap();
    let now = p + 10 * MIN;
    delete_by_sync(&raw, &doomed);

    let day = e.history("2026-12-14", now).unwrap().selected;
    let id_at = |start: i64| {
        day.entries
            .iter()
            .find(|x| x.kind == "focus" && x.start_ms == start)
            .unwrap()
            .id
            .clone()
    };
    let (first_id, second_id) = (id_at(t0), id_at(p));

    let text = String::from_utf8(e.export(ExportFormat::Json, now).unwrap().bytes).unwrap();
    assert!(!text.contains(doomed.as_str()), "the deleted id leaked");
    assert!(!text.contains("Secret plan"), "the deleted title leaked");
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    let sessions = v["sessions"].as_array().unwrap();
    assert_eq!(sessions.len(), 2);
    let first = sessions
        .iter()
        .find(|s| s["id"] == first_id.as_str())
        .unwrap();
    assert_eq!(
        first["taskTime"],
        serde_json::json!([
            { "taskId": spec.as_str(), "task": "Write spec", "focusMs": 10 * MIN },
            { "taskId": review.as_str(), "task": "Review PR", "focusMs": 22 * MIN },
        ])
    );
    assert_eq!(
        first["task"], "Review PR",
        "the session still names its last to-do"
    );
    assert_eq!(first["focusMs"].as_i64(), Some(32 * MIN));
    assert_eq!(first["extraMinutes"].as_i64(), Some(7));
    assert_eq!(first["segments"].as_array().unwrap().len(), 2);

    let second = sessions
        .iter()
        .find(|s| s["id"] == second_id.as_str())
        .unwrap();
    assert_eq!(
        second["taskTime"],
        serde_json::json!([
            { "taskId": review.as_str(), "task": "Review PR", "focusMs": 6 * MIN },
            { "taskId": null, "task": null, "focusMs": 4 * MIN },
        ])
    );
    assert_eq!(second["task"], serde_json::Value::Null);
    assert_eq!(second["focusMs"].as_i64(), Some(10 * MIN));
    assert_eq!(second["outcome"], "partial");

    for s in sessions {
        let sum: i64 = s["taskTime"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["focusMs"].as_i64().unwrap())
            .sum();
        assert_eq!(sum, s["focusMs"].as_i64().unwrap(), "{}", s["id"]);
    }
}

/// NAU-154 correction, scenario 7: a focus that switched to-do mid-run and was then moved from
/// History to a third to-do (US-120) is exported as one row under that to-do, with its
/// Pomodoro, its extra focus and its category; the parts of another split focus whose to-do was
/// deleted (US-128) read untitled; each to-do's CSV minutes and Pomodoros equal the effort
/// Today shows for it; the day still adds up to History; and the JSON's per-to-do time adds up
/// to each session's own focus.
#[test]
fn csv_follows_a_split_focus_that_history_moved_to_another_to_do() {
    let t0 = at(14, 9, 0);
    let (mut e, _raw, _dir) = file_engine("split-relinked", t0);
    let spec = e.task_create(t0, "Write spec", None).unwrap();
    let review = e.task_create(t0, "Review PR", None).unwrap();
    let bug = e.task_create(t0, "Fix login bug", None).unwrap();
    let doomed = e.task_create(t0, "Secret plan", None).unwrap();

    // A completed focus that switches to-do: 10 on "Write spec", 15 on "Review PR", then 7 of
    // extra focus.
    e.start_focus(t0, Some(spec.clone())).unwrap();
    run(&mut e, t0, t0 + 10 * MIN);
    e.link_run(t0 + 10 * MIN, review.clone()).unwrap();
    let deadline = t0 + 25 * MIN;
    run(&mut e, t0 + 10 * MIN, deadline + 1_000);
    run(&mut e, deadline + 1_000, deadline + 7 * MIN);
    e.start_break(deadline + 7 * MIN).unwrap();
    let gap = e
        .snapshot(deadline + 7 * MIN)
        .unwrap()
        .gap_edit
        .unwrap()
        .gap_id;
    e.set_extra_focus(&gap, 7).unwrap();
    run(&mut e, deadline + 7 * MIN, deadline + 13 * MIN);
    // A partial focus that switches to-do: 6 on "Review PR", 4 on a to-do deleted afterwards.
    let p = at(14, 13, 0);
    e.start_focus(p, Some(review.clone())).unwrap();
    run(&mut e, p, p + 6 * MIN);
    e.link_run(p + 6 * MIN, doomed.clone()).unwrap();
    run(&mut e, p + 6 * MIN, p + 10 * MIN);
    e.finish(p + 10 * MIN).unwrap();
    let now = p + 20 * MIN;

    let started = |e: &Engine, at: i64| {
        e.history("2026-12-14", now)
            .unwrap()
            .selected
            .entries
            .iter()
            .find(|x| x.kind == "focus" && x.start_ms == at)
            .unwrap()
            .id
            .clone()
    };
    let first = started(&e, t0);

    // The edits a person makes from History: a category, then moving the whole split focus to
    // "Fix login bug"; then the to-do of the other focus's second part is deleted.
    e.set_session_category(&first, "Study").unwrap();
    e.link_session(&first, Some(&bug)).unwrap();
    e.task_delete(&doomed).unwrap();

    let mut today: Vec<(String, i64, i64, i64)> = e
        .tasks()
        .unwrap()
        .into_iter()
        .map(|t| (t.title, t.pomodoros, t.focus_ms, t.partial_ms))
        .collect();
    today.sort();
    assert_eq!(
        today,
        vec![
            ("Fix login bug".to_string(), 1, 32 * MIN, 0),
            ("Review PR".to_string(), 0, 6 * MIN, 6 * MIN),
            ("Write spec".to_string(), 0, 0, 0),
        ],
        "25 minutes and 7 of extra focus moved to Fix login bug; Review PR keeps its 6"
    );

    let h = e.history("2026-12-14", now).unwrap().selected;
    assert_eq!(
        (h.focus_ms, h.partial_ms, h.pomodoros),
        (42 * MIN, 10 * MIN, 1),
        "32 + 10 minutes of focus, 10 of them partial, one Pomodoro"
    );

    let csv = String::from_utf8(e.export(ExportFormat::Csv, now).unwrap().bytes).unwrap();
    let json = String::from_utf8(e.export(ExportFormat::Json, now).unwrap().bytes).unwrap();
    for text in [&csv, &json] {
        for secret in [doomed.as_str(), "Secret plan"] {
            assert!(!text.contains(secret), "{secret} leaked:\n{text}");
        }
    }

    let (header, rows) = exported_csv(&e, now);
    let focus = focus_rows(&rows, &header, "2026-12-14");
    assert_eq!(
        focus,
        vec![
            (
                "2026-12-14 09:00:00",
                "2026-12-14 09:25:00",
                "32.00",
                "completed",
                "1",
                "Fix login bug",
                "7",
            ),
            (
                "2026-12-14 13:00:00",
                "2026-12-14 13:06:00",
                "6.00",
                "partial",
                "0",
                "Review PR",
                "0",
            ),
            (
                "2026-12-14 13:06:00",
                "2026-12-14 13:10:00",
                "4.00",
                "partial",
                "0",
                "",
                "0",
            ),
        ],
        "{rows:?}"
    );

    let (c_date, c_type) = (column(&header, "date"), column(&header, "type"));
    let (c_min, c_pomo, c_task, c_cat) = (
        column(&header, "minutes"),
        column(&header, "pomodoro"),
        column(&header, "task"),
        column(&header, "category"),
    );
    let on_day = |r: &&Vec<String>| r[c_date] == "2026-12-14";
    assert_eq!(
        rows.iter()
            .filter(|r| on_day(r) && r[c_type] == "focus")
            .map(|r| r[c_cat].as_str())
            .collect::<Vec<_>>(),
        vec!["Study", "General", "General"],
        "every row carries its own session's category: {rows:?}"
    );
    for c in &h.categories {
        let got: f64 = rows
            .iter()
            .filter(|r| r[c_cat] == c.name && r[c_type] == c.kind)
            .fold(0.0, |a, r| a + r[c_min].parse::<f64>().unwrap());
        assert_eq!(
            format!("{got:.2}"),
            format!("{:.2}", c.ms as f64 / MIN as f64),
            "CSV minutes for {} ({}): {rows:?}",
            c.name,
            c.kind
        );
    }

    // Each to-do's CSV minutes and Pomodoros equal the effort Today shows for it. The sums
    // start at zero, so a to-do with no row reads 0.00 and not `f64`'s negative zero.
    for (title, pomodoros, focus_ms, _) in &today {
        let mine: Vec<&Vec<String>> = rows
            .iter()
            .filter(|r| r[c_type] == "focus" && r[c_task] == title.as_str())
            .collect();
        let minutes = mine
            .iter()
            .fold(0.0, |a, r| a + r[c_min].parse::<f64>().unwrap());
        let pomos: i64 = mine.iter().map(|r| r[c_pomo].parse::<i64>().unwrap()).sum();
        assert_eq!(
            format!("{minutes:.2}"),
            format!("{:.2}", *focus_ms as f64 / MIN as f64),
            "{title} minutes: {rows:?}"
        );
        assert_eq!(pomos, *pomodoros, "{title} pomodoros: {rows:?}");
    }

    // The day still adds up to History.
    let day_focus: Vec<&Vec<String>> = rows
        .iter()
        .filter(|r| on_day(r) && r[c_type] == "focus")
        .collect();
    let minutes = day_focus
        .iter()
        .fold(0.0, |a, r| a + r[c_min].parse::<f64>().unwrap());
    let pomos: i64 = day_focus
        .iter()
        .map(|r| r[c_pomo].parse::<i64>().unwrap())
        .sum();
    assert_eq!(
        format!("{minutes:.2}"),
        format!("{:.2}", h.focus_ms as f64 / MIN as f64),
        "{rows:?}"
    );
    assert_eq!(pomos, h.pomodoros, "{rows:?}");

    // JSON: the moved session sits under its new to-do alone, and each session's per-to-do
    // time adds up to its own focus.
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    let sessions = v["sessions"].as_array().unwrap();
    assert_eq!(sessions.len(), 2);
    let first_json = sessions.iter().find(|s| s["id"] == first.as_str()).unwrap();
    assert_eq!(first_json["task"], "Fix login bug");
    assert_eq!(first_json["category"], "Study");
    assert_eq!(first_json["extraMinutes"].as_i64(), Some(7));
    assert_eq!(
        first_json["taskTime"],
        serde_json::json!([
            { "taskId": bug.as_str(), "task": "Fix login bug", "focusMs": 32 * MIN },
        ]),
        "no part of the moved focus is left on the to-dos it ran on"
    );
    assert!(
        v["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["id"] != doomed.as_str()),
        "the deleted to-do is not exported: {json}"
    );
    for s in sessions {
        let sum: i64 = s["taskTime"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["focusMs"].as_i64().unwrap())
            .sum();
        assert_eq!(sum, s["focusMs"].as_i64().unwrap(), "{}", s["id"]);
    }
    assert_eq!(v["days"][0]["focusMs"].as_i64(), Some(h.focus_ms));
    assert_eq!(v["days"][0]["pomodoros"].as_i64(), Some(h.pomodoros));
}

#[test]
fn an_undone_drink_is_left_out_of_the_json_export() {
    let t0 = at(16, 10, 0);
    let mut e = Engine::open_in_memory(t0).unwrap();
    e.water_log(t0, WaterKind::Drank, None).unwrap();
    e.water_log(t0 + MIN, WaterKind::Drank, None).unwrap();
    let id = e.snapshot(t0 + MIN).unwrap().water.last_drink_id.unwrap();
    e.water_undo(t0 + MIN + 1_000, &id).unwrap();
    let out = e.export(ExportFormat::Json, t0 + 2 * MIN).unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out.bytes).unwrap();
    let logs = v["waterLogs"].as_array().unwrap();
    assert_eq!(logs.len(), 1, "the undone drink is not exported");
    assert_eq!(logs[0]["kind"].as_str(), Some("drank"));
}
