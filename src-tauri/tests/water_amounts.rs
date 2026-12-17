//! Water amounts, servings, corrections, targets and work-hour reminders (NAU-363), driven
//! through the engine with a fake clock, the same way the commands and scheduler drive it.
use std::collections::BTreeMap;
use std::path::PathBuf;

use chrono::{Local, NaiveDate, TimeZone};
use rusqlite::Connection;
use work_time_lib::engine::Engine;
use work_time_lib::export::ExportFormat;
use work_time_lib::model::CommandError;
use work_time_lib::sync::store::{self, FieldValue, Record};
use work_time_lib::water::{DrinkInput, Serving, WaterKind, WaterSettings};

const MIN: i64 = 60_000;
const SEC: i64 = 1_000;

/// A local wall-clock moment on 2026-12-14, so every step stays on one local day in any zone.
fn at(h: u32, m: u32) -> i64 {
    let d = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
    Local
        .from_local_datetime(&d.and_hms_opt(h, m, 0).unwrap())
        .earliest()
        .unwrap()
        .timestamp_millis()
}

fn temp_db(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "wt-water-amounts-{name}-{}-{}",
        std::process::id(),
        at(0, 0)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("work-time.db")
}

fn amount(ml: i64, name: Option<&str>) -> DrinkInput {
    DrinkInput {
        serving_id: None,
        ml: Some(ml),
        name: name.map(String::from),
    }
}

fn serving(id: &str) -> DrinkInput {
    DrinkInput {
        serving_id: Some(id.into()),
        ..DrinkInput::default()
    }
}

/// Turns a current database back into the count-only shape it had before amounts (schema
/// version 7): the water table exactly as migration 6 built it, and no removal stash.
fn downgrade_to_count_only(db: &PathBuf) {
    let c = Connection::open(db).unwrap();
    c.execute_batch(
        r#"
        DROP TABLE water_removed;
        CREATE TABLE water_v7 (
          id TEXT PRIMARY KEY,
          at INTEGER NOT NULL,
          kind TEXT NOT NULL CHECK (kind IN ('drank','skip','nudge')),
          break_id TEXT,
          answer TEXT CHECK (answer IS NULL OR answer IN ('drank','skip')),
          answered_at INTEGER,
          CHECK (kind = 'nudge' OR answer IS NULL),
          CHECK (break_id IS NULL OR kind = 'nudge')
        );
        INSERT INTO water_v7 (id, at, kind, break_id, answer, answered_at)
          SELECT id, at, kind, break_id, answer, answered_at FROM water;
        DROP TABLE water;
        ALTER TABLE water_v7 RENAME TO water;
        CREATE INDEX water_kind_at ON water(kind, at);
        CREATE TRIGGER sync_water_insert AFTER INSERT ON water
        WHEN new.kind IN ('drank', 'skip') AND (SELECT applying FROM sync_state WHERE id = 1) = 0
        BEGIN
          INSERT OR REPLACE INTO sync_dirty VALUES ('water', new.id, 'core', CAST(unixepoch('subsec') * 1000 AS INTEGER));
        END;
        PRAGMA user_version = 7;
        "#,
    )
    .unwrap();
    let cols: Vec<String> = c
        .prepare("PRAGMA table_info(water)")
        .unwrap()
        .query_map([], |r| r.get(1))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert!(!cols.contains(&"ml".to_string()), "fixture is count-only");
}

#[test]
fn upgrading_a_count_only_profile_keeps_every_drink_and_setting_and_never_guesses_amounts() {
    let db = temp_db("upgrade");
    let mut e = Engine::open(&db, at(8, 0)).unwrap();
    // The person had opted out of break reminders, picked 90 min, a 6-drink target and timed
    // reminders every 30 min, and logged two drinks today and one yesterday.
    e.water_settings(
        at(8, 0),
        WaterSettings {
            enabled: false,
            interval_min: 90,
            target: Some(6),
            timed_min: Some(30),
        },
    )
    .unwrap();
    drop(e);
    downgrade_to_count_only(&db);
    {
        let c = Connection::open(&db).unwrap();
        c.execute_batch(&format!(
            "INSERT INTO water (id, at, kind) VALUES ('old-yesterday', {}, 'drank');
             INSERT INTO water (id, at, kind) VALUES ('old-1', {}, 'drank');
             INSERT INTO water (id, at, kind) VALUES ('old-2', {}, 'drank');",
            at(9, 0) - 24 * 60 * MIN,
            at(8, 30),
            at(9, 15),
        ))
        .unwrap();
    }

    let mut e = Engine::open(&db, at(10, 0)).unwrap();
    let w = e.snapshot(at(10, 0)).unwrap().water;
    assert_eq!(w.drinks_today, 2, "both older drinks still count today");
    assert_eq!(w.unknown_today, 2, "their amounts stay unknown");
    assert_eq!(w.ml_today, 0, "no volume is guessed for them");
    assert!(w.drinks.iter().all(|d| d.ml.is_none() && d.name.is_none()));
    assert_eq!(
        (w.enabled, w.interval_min, w.target, w.timed_min),
        (false, 90, Some(6), Some(30)),
        "opt-outs, interval, target and timed cadence survive the upgrade"
    );
    assert_eq!(w.target_ml, None);
    assert_eq!(w.default_serving_id, "glass");

    // A new drink from the header carries the header serving's amount; the old ones don't.
    e.water_log(at(10, 0), WaterKind::Drank, None).unwrap();
    let w = e.snapshot(at(10, 0)).unwrap().water;
    assert_eq!((w.drinks_today, w.ml_today, w.unknown_today), (3, 250, 2));
    assert_eq!(w.drinks[0].ml, Some(250));
    assert_eq!(w.drinks[0].name.as_deref(), Some("Glass"));

    // History's dated counts are unchanged by amounts.
    let today = e.history("2026-12-14", at(10, 0)).unwrap();
    assert_eq!(today.selected.drinks_logged, 3);
    let yesterday = e.history("2026-12-13", at(10, 0)).unwrap();
    assert_eq!(yesterday.selected.drinks_logged, 1);

    // Restart: the same rows, amounts and unknowns read back from disk.
    drop(e);
    let e = Engine::open(&db, at(10, 5)).unwrap();
    let w = e.snapshot(at(10, 5)).unwrap().water;
    assert_eq!((w.drinks_today, w.ml_today, w.unknown_today), (3, 250, 2));
    let ids: Vec<&str> = w.drinks.iter().map(|d| d.id.as_str()).collect();
    assert!(ids.contains(&"old-1") && ids.contains(&"old-2"));
}

#[test]
fn replaying_the_amount_migration_is_harmless() {
    let db = temp_db("replay");
    let mut e = Engine::open(&db, at(9, 0)).unwrap();
    e.water_drink(at(9, 0), WaterKind::Drank, None, &amount(330, Some("Can")))
        .unwrap();
    drop(e);
    Connection::open(&db)
        .unwrap()
        .execute_batch("PRAGMA user_version = 7;")
        .unwrap();
    let e = Engine::open(&db, at(9, 1)).unwrap();
    let w = e.snapshot(at(9, 1)).unwrap().water;
    assert_eq!((w.drinks_today, w.ml_today), (1, 330));
    assert_eq!(w.drinks[0].name.as_deref(), Some("Can"));
}

#[test]
fn drinks_log_the_header_serving_a_picked_serving_or_a_typed_amount() {
    let mut e = Engine::open_in_memory(at(9, 0)).unwrap();
    let w = e.snapshot(at(9, 0)).unwrap().water;
    assert_eq!(
        w.servings
            .iter()
            .map(|s| (s.name.as_str(), s.ml))
            .collect::<Vec<_>>(),
        vec![("Glass", 250), ("Mug", 350), ("Bottle", 500)]
    );
    assert_eq!((w.target, w.target_ml), (None, None), "no default target");

    e.water_log(at(9, 0), WaterKind::Drank, None).unwrap();
    e.water_drink(at(9, 10), WaterKind::Drank, None, &serving("bottle"))
        .unwrap();
    e.water_drink(at(9, 20), WaterKind::Drank, None, &amount(180, None))
        .unwrap();
    e.water_drink(
        at(9, 30),
        WaterKind::Drank,
        None,
        &amount(40, Some("  Espresso ")),
    )
    .unwrap();
    let w = e.snapshot(at(9, 30)).unwrap().water;
    assert_eq!((w.drinks_today, w.ml_today), (4, 970));
    let rows: Vec<(Option<i64>, Option<&str>)> =
        w.drinks.iter().map(|d| (d.ml, d.name.as_deref())).collect();
    assert_eq!(
        rows,
        vec![
            (Some(40), Some("Espresso")),
            (Some(180), None),
            (Some(500), Some("Bottle")),
            (Some(250), Some("Glass")),
        ],
        "newest first"
    );

    for bad in [amount(0, None), amount(5, None), amount(3001, None)] {
        assert!(matches!(
            e.water_drink(at(9, 40), WaterKind::Drank, None, &bad),
            Err(CommandError::Invalid(_))
        ));
    }
    assert!(matches!(
        e.water_drink(at(9, 40), WaterKind::Drank, None, &serving("nope")),
        Err(CommandError::NotFound(_))
    ));
    assert_eq!(e.snapshot(at(9, 40)).unwrap().water.drinks_today, 4);
}

#[test]
fn drank_on_a_reminder_logs_the_header_serving_and_skip_logs_no_amount() {
    let mut e = Engine::open_in_memory(at(9, 0)).unwrap();
    e.water_servings(
        vec![Serving {
            id: "flask".into(),
            name: "Flask".into(),
            ml: 600,
        }],
        "flask",
    )
    .unwrap();
    e.start_focus(at(9, 0), None).unwrap();
    let mut t = at(9, 0);
    while t < at(9, 26) {
        t += 15 * SEC;
        e.tick(t).unwrap();
    }
    e.start_break(at(9, 26)).unwrap();
    let n = e.snapshot(at(9, 26)).unwrap().water.nudge.unwrap();
    let before = e.snapshot(at(9, 26)).unwrap();
    e.water_log(at(9, 27), WaterKind::Drank, Some(&n.id))
        .unwrap();
    let after = e.snapshot(at(9, 27)).unwrap();
    assert_eq!((after.water.drinks_today, after.water.ml_today), (1, 600));
    assert_eq!(
        after.break_deadline_ms, before.break_deadline_ms,
        "break untouched"
    );
    assert_eq!(after.phase, "break");
}

#[test]
fn servings_are_edited_validated_and_kept_across_a_restart_without_changing_logged_drinks() {
    let db = temp_db("servings");
    let mut e = Engine::open(&db, at(9, 0)).unwrap();
    e.water_log(at(9, 0), WaterKind::Drank, None).unwrap();
    let list = vec![
        Serving {
            id: "glass".into(),
            name: "Tall glass".into(),
            ml: 300,
        },
        Serving {
            id: "s-new".into(),
            name: "Sparkling water from the big office fridge bottle".into(),
            ml: 330,
        },
    ];
    e.water_servings(list.clone(), "s-new").unwrap();
    for (bad, def) in [
        (vec![], "glass"),
        (list.clone(), "missing"),
        (
            vec![Serving {
                name: "   ".into(),
                ..list[0].clone()
            }],
            "glass",
        ),
        (
            vec![Serving {
                ml: 0,
                ..list[0].clone()
            }],
            "glass",
        ),
        (vec![list[0].clone(), list[0].clone()], "glass"),
    ] {
        assert!(matches!(
            e.water_servings(bad, def),
            Err(CommandError::Invalid(_))
        ));
    }
    drop(e);
    let mut e = Engine::open(&db, at(9, 5)).unwrap();
    let w = e.snapshot(at(9, 5)).unwrap().water;
    assert_eq!(w.servings, list);
    assert_eq!(w.default_serving_id, "s-new");
    assert_eq!(
        (w.drinks[0].ml, w.drinks[0].name.as_deref()),
        (Some(250), Some("Glass")),
        "an earlier drink keeps the amount it was logged with"
    );
    e.water_log(at(9, 6), WaterKind::Drank, None).unwrap();
    assert_eq!(e.snapshot(at(9, 6)).unwrap().water.ml_today, 250 + 330);
}

#[test]
fn a_target_is_drinks_or_an_amount_never_both_and_reminder_saves_keep_it() {
    let mut e = Engine::open_in_memory(at(9, 0)).unwrap();
    e.water_target(None, Some(2000)).unwrap();
    let w = e.snapshot(at(9, 0)).unwrap().water;
    assert_eq!((w.target, w.target_ml), (None, Some(2000)));
    // Changing reminders (which re-sends the drinks target, here none) keeps the amount target.
    e.water_settings(
        at(9, 1),
        WaterSettings {
            enabled: true,
            interval_min: 60,
            target: w.target,
            timed_min: Some(60),
        },
    )
    .unwrap();
    assert_eq!(e.snapshot(at(9, 1)).unwrap().water.target_ml, Some(2000));
    e.water_target(Some(8), None).unwrap();
    let w = e.snapshot(at(9, 2)).unwrap().water;
    assert_eq!((w.target, w.target_ml), (Some(8), None));
    e.water_target(None, None).unwrap();
    let w = e.snapshot(at(9, 3)).unwrap().water;
    assert_eq!((w.target, w.target_ml), (None, None));
    for (d, m) in [
        (Some(6), Some(2000)),
        (Some(0), None),
        (None, Some(100)),
        (None, Some(20_000)),
    ] {
        assert!(matches!(
            e.water_target(d, m),
            Err(CommandError::Invalid(_))
        ));
    }
}

#[test]
fn removing_a_drink_corrects_today_and_history_and_undo_restores_it() {
    let mut e = Engine::open_in_memory(at(9, 0)).unwrap();
    e.water_drink(at(9, 0), WaterKind::Drank, None, &serving("mug"))
        .unwrap();
    e.water_drink(at(10, 0), WaterKind::Drank, None, &serving("bottle"))
        .unwrap();
    e.water_log(at(11, 0), WaterKind::Drank, None).unwrap();
    let w = e.snapshot(at(11, 0)).unwrap().water;
    let mug = w.drinks.iter().find(|d| d.ml == Some(350)).unwrap().clone();

    // An older drink can be removed, not only the latest.
    e.water_remove(at(11, 30), &mug.id).unwrap();
    let w = e.snapshot(at(11, 30)).unwrap().water;
    assert_eq!((w.drinks_today, w.ml_today), (2, 750));
    assert!(w.drinks.iter().all(|d| d.id != mug.id));
    assert_eq!(
        e.history("2026-12-14", at(11, 30))
            .unwrap()
            .selected
            .drinks_logged,
        2
    );
    assert!(matches!(
        e.water_remove(at(11, 31), &mug.id),
        Err(CommandError::NotFound(_))
    ));

    // Undo puts it back at its original time and amount.
    e.water_restore(at(11, 32), &mug.id).unwrap();
    let w = e.snapshot(at(11, 32)).unwrap().water;
    assert_eq!((w.drinks_today, w.ml_today), (3, 1100));
    let back = w.drinks.iter().find(|d| d.ml == Some(350)).unwrap();
    assert_eq!((back.at, back.name.as_deref()), (mug.at, Some("Mug")));
    assert_ne!(
        back.id, mug.id,
        "it returns under a new id; the old one stays deleted"
    );
    assert_eq!(
        e.history("2026-12-14", at(11, 32))
            .unwrap()
            .selected
            .drinks_logged,
        3
    );
    assert!(e.water_restore(at(11, 33), &mug.id).is_err(), "only once");

    // A removal older than the undo window can't be undone.
    let back_id = back.id.clone();
    e.water_remove(at(12, 0), &back_id).unwrap();
    assert!(matches!(
        e.water_restore(at(12, 6), &back_id),
        Err(CommandError::Invalid(_))
    ));
    assert_eq!(e.snapshot(at(12, 6)).unwrap().water.drinks_today, 2);
}

#[test]
fn work_hours_hold_back_timed_and_break_reminders_and_move_the_next_one_into_hours() {
    let mut e = Engine::open_in_memory(at(7, 0)).unwrap();
    e.water_settings(
        at(7, 0),
        WaterSettings {
            enabled: true,
            interval_min: 60,
            target: None,
            timed_min: Some(30),
        },
    )
    .unwrap();
    e.water_hours(Some((9 * 60, 17 * 60))).unwrap();
    for bad in [
        Some((600, 540)),
        Some((600, 600)),
        Some((-1, 60)),
        Some((60, 1441)),
    ] {
        assert!(matches!(e.water_hours(bad), Err(CommandError::Invalid(_))));
    }
    let w = e.snapshot(at(7, 0)).unwrap().water;
    assert_eq!((w.hours_from, w.hours_to), (Some(540), Some(1020)));
    assert_eq!(
        w.next_reminder_at,
        Some(at(9, 0)),
        "07:30 is outside work hours, so the next one is at 09:00"
    );

    // Before work: no timed card however long it has been.
    let mut t = at(7, 0);
    while t < at(8, 59) {
        t += 15 * SEC;
        e.tick(t).unwrap();
    }
    assert!(e.snapshot(at(8, 59)).unwrap().water.nudge.is_none());
    // From 09:00 the overdue timed reminder fires once.
    while t < at(9, 1) {
        t += 15 * SEC;
        e.tick(t).unwrap();
    }
    let n = e
        .snapshot(at(9, 1))
        .unwrap()
        .water
        .nudge
        .expect("timed card at 09:00");
    assert!(n.timed);
    assert!(n.at >= at(9, 0) && n.at < at(9, 1));

    // After work: answered card, then nothing more until 09:00 tomorrow.
    e.water_log(at(9, 1), WaterKind::Skip, Some(&n.id)).unwrap();
    e.water_hours(Some((9 * 60, 9 * 60 + 30))).unwrap();
    let w = e.snapshot(at(9, 2)).unwrap().water;
    assert_eq!(
        w.next_reminder_at,
        Some(at(9, 0) + 24 * 60 * MIN),
        "09:31 is after hours, so tomorrow at 09:00"
    );
    while t < at(10, 0) {
        t += 15 * SEC;
        e.tick(t).unwrap();
    }
    assert!(e.snapshot(at(10, 0)).unwrap().water.nudge.is_none());

    // Lifting the limit lets the overdue reminder through.
    e.water_hours(None).unwrap();
    e.tick(at(10, 0) + 15 * SEC).unwrap();
    assert!(e.snapshot(at(10, 1)).unwrap().water.nudge.is_some());
}

#[test]
fn a_break_outside_work_hours_brings_no_card_and_the_next_break_time_is_shown() {
    let mut e = Engine::open_in_memory(at(17, 0)).unwrap();
    e.water_hours(Some((9 * 60, 17 * 60))).unwrap();
    e.start_focus(at(17, 0), None).unwrap();
    let mut t = at(17, 0);
    while t < at(17, 26) {
        t += 15 * SEC;
        e.tick(t).unwrap();
    }
    e.start_break(at(17, 26)).unwrap();
    let s = e.snapshot(at(17, 26)).unwrap();
    assert_eq!(s.phase, "break");
    assert!(s.water.nudge.is_none(), "no card after work hours");

    let mut e = Engine::open_in_memory(at(9, 0)).unwrap();
    e.water_log(at(9, 0), WaterKind::Drank, None).unwrap();
    let w = e.snapshot(at(9, 0)).unwrap().water;
    assert_eq!(
        w.next_break_after,
        Some(at(10, 0)),
        "a break from 10:00 brings one"
    );
    assert_eq!(w.next_reminder_at, None, "no timed reminders");
}

#[test]
fn json_export_carries_known_amounts_and_null_for_unknown_ones() {
    let db = temp_db("export");
    let e = Engine::open(&db, at(9, 0)).unwrap();
    drop(e);
    downgrade_to_count_only(&db);
    Connection::open(&db)
        .unwrap()
        .execute(
            "INSERT INTO water (id, at, kind) VALUES ('old', ?1, 'drank')",
            [at(8, 0)],
        )
        .unwrap();
    let mut e = Engine::open(&db, at(9, 0)).unwrap();
    e.water_drink(at(9, 0), WaterKind::Drank, None, &serving("mug"))
        .unwrap();
    let out = e.export(ExportFormat::Json, at(9, 1)).unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out.bytes).unwrap();
    let logs = v["waterLogs"].as_array().unwrap();
    assert_eq!(logs.len(), 2);
    assert_eq!(logs[0]["kind"], "drank");
    assert!(
        logs[0]["ml"].is_null(),
        "unknown stays unknown: {}",
        logs[0]
    );
    assert_eq!(logs[1]["ml"], 350);
    assert_eq!(logs[1]["name"], "Mug");
}

#[test]
fn a_drink_synced_from_an_older_computer_applies_with_an_unknown_amount() {
    let db = temp_db("oldcore");
    let mut e = Engine::open(&db, at(9, 0)).unwrap();
    e.water_drink(at(9, 0), WaterKind::Drank, None, &serving("mug"))
        .unwrap();
    drop(e);
    let mut c = store::open(&db).unwrap();
    let fv = |v: serde_json::Value| FieldValue {
        v,
        hlc: format!("{}-0000-devold", at(9, 0)),
    };
    let rec = |id: &str, core: serde_json::Value| Record {
        seq: 1,
        kind: "water".into(),
        id: id.into(),
        fields: BTreeMap::from([("core".to_string(), fv(core))]),
    };
    store::apply_page(
        &mut c,
        "user_ana",
        &[
            rec("from-old", serde_json::json!({ "at": at(8, 0), "kind": "drank" })),
            rec(
                "from-new",
                serde_json::json!({ "at": at(8, 30), "kind": "drank", "ml": 500, "name": "Bottle" }),
            ),
            rec(
                "bad-amount",
                serde_json::json!({ "at": at(8, 45), "kind": "drank", "ml": 999_999 }),
            ),
        ],
        1,
    )
    .unwrap();
    drop(c);
    let e = Engine::open(&db, at(9, 5)).unwrap();
    let w = e.snapshot(at(9, 5)).unwrap().water;
    assert_eq!(w.drinks_today, 4);
    assert_eq!(w.ml_today, 350 + 500);
    assert_eq!(
        w.unknown_today, 2,
        "an old record and an impossible amount stay unknown"
    );
    // What this computer uploads for its own drink includes the amount.
    let c = Connection::open(&db).unwrap();
    let mine: (i64, String) = c
        .query_row(
            "SELECT ml, name FROM water WHERE id NOT IN ('from-old', 'from-new', 'bad-amount')",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(mine, (350, "Mug".to_string()));
}

#[test]
fn undo_takes_back_the_drink_just_logged_even_when_a_synced_drink_is_dated_later() {
    let db = temp_db("undo-synced");
    let mut e = Engine::open(&db, at(20, 0)).unwrap();
    drop(e);
    // Another computer's Mug, dated 20:05, arrives before this computer logs at 20:00.
    let mut c = store::open(&db).unwrap();
    store::apply_page(
        &mut c,
        "user_ana",
        &[Record {
            seq: 1,
            kind: "water".into(),
            id: "synced-mug".into(),
            fields: BTreeMap::from([(
                "core".to_string(),
                FieldValue {
                    v: serde_json::json!({ "at": at(20, 5), "kind": "drank", "ml": 350, "name": "Mug" }),
                    hlc: format!("{}-0000-devother", at(20, 5)),
                },
            )]),
        }],
        1,
    )
    .unwrap();
    drop(c);
    e = Engine::open(&db, at(20, 0)).unwrap();
    e.water_log(at(20, 0), WaterKind::Drank, None).unwrap();
    let w = e.snapshot(at(20, 0)).unwrap().water;
    let mine = w
        .drinks
        .iter()
        .find(|d| d.ml == Some(250))
        .unwrap()
        .id
        .clone();
    assert_eq!(
        w.last_drink_id.as_deref(),
        Some(mine.as_str()),
        "Undo offers this drink"
    );
    e.water_undo(at(20, 0) + SEC, &mine).unwrap();
    let w = e.snapshot(at(20, 0) + SEC).unwrap().water;
    assert_eq!(w.drinks.len(), 1);
    assert_eq!(w.drinks[0].id, "synced-mug", "the synced Mug stays");
}

#[test]
fn an_overdue_reminder_after_work_hours_comes_at_the_next_start_of_work() {
    let db = temp_db("overdue");
    let mut e = Engine::open(&db, at(15, 0)).unwrap();
    e.water_settings(
        at(15, 0),
        WaterSettings {
            enabled: true,
            interval_min: 60,
            target: None,
            timed_min: Some(30),
        },
    )
    .unwrap();
    e.water_hours(Some((9 * 60, 18 * 60))).unwrap();
    e.water_log(at(16, 0), WaterKind::Drank, None).unwrap();
    drop(e);
    // Closed before 16:30 and opened again at 20:00: nothing ticked in between.
    let e = Engine::open(&db, at(20, 0)).unwrap();
    let w = e.snapshot(at(20, 0)).unwrap().water;
    let tomorrow_nine = at(9, 0) + 24 * 60 * MIN;
    assert_eq!(
        w.next_reminder_at,
        Some(tomorrow_nine),
        "not 'due now' after hours"
    );
    assert_eq!(w.next_break_after, Some(tomorrow_nine));
    assert!(w.nudge.is_none());
    // Inside work hours an overdue reminder still reads as due.
    let e2 = Engine::open(&db, at(16, 40)).unwrap();
    assert_eq!(
        e2.snapshot(at(16, 40)).unwrap().water.next_reminder_at,
        Some(at(16, 30))
    );
}
