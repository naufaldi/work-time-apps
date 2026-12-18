//! The sync adapter's side of water amounts (NAU-363), deferred from the core port (NAU-422):
//! drinks pulled from another computer, through `sync::store::apply_page`. Ported from main's
//! `src-tauri/tests/water_amounts.rs`.
use std::collections::BTreeMap;
use std::path::PathBuf;

use chrono::{Local, NaiveDate, TimeZone};
use rusqlite::Connection;
use work_time_core::engine::Engine;
use work_time_core::water::{DrinkInput, WaterKind};

use crate::account::sync::store::{self, FieldValue, Record};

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
        "wt-water-sync-{name}-{}-{}",
        std::process::id(),
        at(0, 0)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("work-time.db")
}

fn serving(id: &str) -> DrinkInput {
    DrinkInput {
        serving_id: Some(id.into()),
        ..DrinkInput::default()
    }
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
