use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use work_time_core::{
    activity::{Action, Sample, Status},
    engine::Engine,
};

const START: i64 = 1_797_238_800_000;
const M: i64 = 60_000;

#[test]
fn switching_profiles_drops_consent_and_never_carries_the_ledger() {
    use work_time_core::profile;
    let base = std::env::temp_dir().join(uuid::Uuid::now_v7().to_string());
    let local = profile::local_profile(&base);
    let other = profile::account_profile(&base, "synthetic");
    let (mut e, _) = profile::open_profile(&local, START).unwrap();
    e.activity(
        START,
        0,
        Action::Enable(Box::new(|| Sample::App("Code".into(), 0))),
    )
    .unwrap();
    e.tick(START + M).unwrap();
    profile::switch_profile(&mut e, &other, START + M).unwrap();
    e.tick(START + 2 * M).unwrap();
    let r = e.activity(START + 2 * M, 0, Action::Review).unwrap();
    assert_eq!((r.active, r.status), (0, Status::Off));
    profile::switch_profile(&mut e, &local, START + 2 * M).unwrap();
    let r = e.activity(START + 2 * M, 0, Action::Review).unwrap();
    assert_eq!((r.active, r.status), (1, Status::Off));
    drop(e);
    std::fs::remove_dir_all(base).unwrap();
}

#[test]
fn waking_does_not_charge_the_sleep_gap_to_the_app_on_screen() {
    let mut e = Engine::open_in_memory(START).unwrap();
    e.activity(
        START,
        0,
        Action::Enable(Box::new(|| Sample::App("Code".into(), 0))),
    )
    .unwrap();
    e.tick(START + 10 * M).unwrap();
    e.tick(START + 11 * M).unwrap();
    let r = e.activity(START + 11 * M, 0, Action::Review).unwrap();
    assert_eq!((r.asleep, r.active), (10, 1));
}

#[test]
fn access_denial_and_invalid_identity_never_record_content_or_stop_focus() {
    let mut e = Engine::open_in_memory(START).unwrap();
    e.start_focus(START, None).unwrap();
    let r = e
        .activity(START, 0, Action::Enable(Box::new(|| Sample::Unavailable)))
        .unwrap();
    assert_eq!(r.status, Status::Unavailable);
    e.activity(
        START,
        0,
        Action::Enable(Box::new(|| {
            Sample::App("https://fixture.invalid/path?q=private".into(), 0)
        })),
    )
    .unwrap();
    for n in 1..=50 {
        e.tick(START + n * M / 2).unwrap();
    }
    let r = e.activity(START + 25 * M, 0, Action::Review).unwrap();
    assert_eq!(
        (r.active, r.untracked, r.focus, r.pomodoros),
        (0, r.wall, 25, 1)
    );
    assert!(r.rows.is_empty());
}

#[test]
fn privacy_boundaries_win_and_every_minute_has_one_home() {
    let mut engine = Engine::open_in_memory(START).unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    let report = engine.activity(START, 0, Action::Review).unwrap();
    assert_eq!(report.status, Status::Off);
    let source = move || {
        let n = seen.fetch_add(1, Ordering::SeqCst);
        match n {
            0..=6 => Sample::App("Code".into(), n as i64 * M),
            7 => Sample::Locked,
            8 => Sample::App("Chrome".into(), 0),
            _ => Sample::App("Minecraft".into(), 0),
        }
    };
    engine
        .activity(START, 0, Action::Enable(Box::new(source)))
        .unwrap();
    for m in 1..=9 {
        engine.tick(START + m * M).unwrap();
        engine.tick(START + m * M).unwrap();
    }
    let now = START + 9 * M;
    let r = engine.activity(now, 0, Action::Pause).unwrap();
    assert_eq!(r.away, 6);
    assert_eq!(r.asleep, 1);
    assert_eq!(r.active, 2);
    assert_eq!(r.rows[1].label(), "Chrome · site unknown");
    engine.tick(now + 3 * M).unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 10);
    let now = now + 3 * M;
    engine
        .activity(now, 0, Action::Ignore("Minecraft".into()))
        .unwrap();
    engine
        .activity(now, 0, Action::Tag(START..START + 6 * M, "Learning"))
        .unwrap();
    let r = engine
        .activity(now, 0, Action::Delete(START + 8 * M..now))
        .unwrap();
    assert_eq!(
        (r.active, r.away, r.asleep, r.ignored, r.paused, r.deleted),
        (1, 6, 1, 0, 0, 4)
    );
    assert_eq!(r.untracked + 8 + 4, r.wall);
    assert_eq!(r.rows.last().unwrap().category, "Learning");
    assert!(r
        .rows
        .iter()
        .all(|row| row.app != "Minecraft" && row.app != "Code"));
}

#[test]
fn retroactive_rules_do_not_override_one_off_edits_or_inflate_focus() {
    let mut e = Engine::open_in_memory(START).unwrap();
    e.start_focus(START, None).unwrap();
    e.activity(
        START,
        0,
        Action::Enable(Box::new(|| Sample::App("YouTube".into(), 0))),
    )
    .unwrap();
    for n in 1..=150 {
        e.tick(START + n * M / 2).unwrap();
    }
    let now = START + 75 * M;
    let r = e.activity(now, 0, Action::Review).unwrap();
    assert_eq!(r.categories["Entertainment"], 75);
    let r = e
        .activity(now, 0, Action::Tag(START..START + 70 * M, "Learning"))
        .unwrap();
    assert_eq!(
        (
            r.categories["Learning"],
            r.categories["Entertainment"],
            r.active
        ),
        (70, 5, 75)
    );
    e.activity(now, 0, Action::Off).unwrap();
    let later = now + 7 * 24 * 60 * M;
    let r = e
        .activity(later, 1, Action::Rule("YouTube".into(), "Games"))
        .unwrap();
    assert_eq!(
        (r.categories["Learning"], r.categories["Games"], r.active),
        (70, 5, 75)
    );
    let r = e
        .activity(later, 1, Action::Delete(START..START + 5 * M))
        .unwrap();
    assert_eq!((r.focus, r.pomodoros, r.covered, r.active), (25, 1, 20, 70));
}
