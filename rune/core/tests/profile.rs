//! Profiles (TRD §6.2, §6.4): each account's database sits in its own folder, the open
//! profile swaps only between runs, and sign-out removes this computer's copy — finishing an
//! interrupted cleanup at the next launch, never touching another account's saved session.
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use work_time_core::engine::Engine;
use work_time_core::model::{Alert, CommandError};
use work_time_core::profile::{
    account_profile, database, finish_sign_out, finish_unfinished_cleanup, local_profile,
    open_profile, profile_key, record_sign_out_intent, remove_account_data, switch_blocker,
    switch_profile, Cleanup, TokenStore,
};

const MIN: i64 = 60_000;
const SEC: i64 = 1_000;
// 2026-12-14 09:00:00 UTC
const T0: i64 = 1_797_238_800_000;

fn temp_base(name: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!("wt-profile-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    base
}

fn run(e: &mut Engine, from: i64, to: i64) {
    let mut t = from + SEC;
    while t <= to {
        e.tick(t).unwrap();
        t += SEC;
    }
}

#[derive(Default)]
struct MemoryStore {
    deleted: Mutex<Vec<String>>,
}

impl TokenStore for MemoryStore {
    fn delete(&self, account_id: &str) -> Result<(), String> {
        self.deleted.lock().unwrap().push(account_id.to_string());
        Ok(())
    }
}

struct Forget {
    calls: Mutex<Vec<String>>,
    fail: Mutex<bool>,
}

impl Forget {
    fn ok() -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            fail: Mutex::new(false),
        }
    }
}

fn forget_fn(f: &Forget) -> impl Fn(&Path) -> Result<(), String> + '_ {
    move |dir: &Path| {
        f.calls.lock().unwrap().push(dir.display().to_string());
        if *f.fail.lock().unwrap() {
            Err("calendar still holds a grant".into())
        } else {
            Ok(())
        }
    }
}

#[test]
fn each_account_gets_its_own_profile_folder_and_the_id_is_never_a_path() {
    let base = temp_base("keys");
    assert_eq!(local_profile(&base), base.join("profiles").join("local"));
    let ana = account_profile(&base, "user_ana");
    let bo = account_profile(&base, "user_bo");
    assert_eq!(ana, base.join("profiles").join(profile_key("user_ana")));
    assert_ne!(ana, bo);
    assert!(ana.starts_with(base.join("profiles")));
    let hostile = profile_key("../../etc/../user_ana");
    assert!(!hostile.contains('/') && !hostile.contains('\\'));
    assert!(account_profile(&base, "../../etc/../user_ana").starts_with(base.join("profiles")));
    assert!(profile_key("user_ana").starts_with("acct-user_ana-"));
    assert_eq!(database(&ana), ana.join("work-time.db"));
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn sign_out_removes_the_accounts_session_tokens_and_data_from_this_computer() {
    let base = temp_base("signout");
    let store = MemoryStore::default();
    let forget = Forget::ok();
    let cancel = forget_fn(&forget);
    let cleanup = Cleanup {
        tokens: &store,
        forget: &cancel,
    };
    let dir = account_profile(&base, "user_ana");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(database(&dir), b"ana's data").unwrap();
    std::fs::write(
        base.join("session.json"),
        br#"{"account":{"id":"user_ana","email":null,"name":null}}"#,
    )
    .unwrap();

    remove_account_data(&base, &cleanup, "user_ana").unwrap();

    assert!(!dir.exists(), "the profile folder is gone");
    assert!(!base.join("session.json").exists());
    assert!(!base.join("signout-pending.json").exists());
    assert_eq!(*store.deleted.lock().unwrap(), vec!["user_ana".to_string()]);
    assert_eq!(
        *forget.calls.lock().unwrap(),
        vec![dir.display().to_string()]
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn sign_out_without_deleting_data_keeps_the_profile_for_the_next_sign_in() {
    let base = temp_base("keep-data");
    let store = MemoryStore::default();
    let forget = Forget::ok();
    let cancel = forget_fn(&forget);
    let cleanup = Cleanup {
        tokens: &store,
        forget: &cancel,
    };
    let dir = account_profile(&base, "user_ana");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(database(&dir), b"ana's data").unwrap();
    std::fs::write(
        base.join("session.json"),
        br#"{"account":{"id":"user_ana","email":null,"name":null}}"#,
    )
    .unwrap();

    finish_sign_out(&base, &cleanup, "user_ana", false).unwrap();

    assert!(
        database(&dir).exists(),
        "the to-dos stay for when she signs in again"
    );
    assert!(!base.join("session.json").exists());
    assert!(!base.join("signout-pending.json").exists());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn an_interrupted_cleanup_finishes_at_the_next_launch_and_never_touches_another_account() {
    let base = temp_base("interrupted");
    let dir = account_profile(&base, "user_ana");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(database(&dir), b"ana's data").unwrap();
    std::fs::write(
        base.join("session.json"),
        br#"{"account":{"id":"user_ana","email":null,"name":null}}"#,
    )
    .unwrap();
    let store = MemoryStore::default();
    let forget = Forget::ok();
    *forget.fail.lock().unwrap() = true;
    let cancel = forget_fn(&forget);
    let cleanup = Cleanup {
        tokens: &store,
        forget: &cancel,
    };

    // Cleanup starts, the Calendar hook fails, so the marker stays and the profile is still here.
    record_sign_out_intent(&base, "user_ana", true).unwrap();
    let interrupted = finish_sign_out(&base, &cleanup, "user_ana", true);
    assert!(interrupted.is_err());
    assert!(base.join("signout-pending.json").exists());
    assert!(
        dir.exists(),
        "nothing is half-removed while the marker stays"
    );

    // Next launch: the hook works again, and the unfinished sign-out is finished.
    *forget.fail.lock().unwrap() = false;
    assert!(finish_unfinished_cleanup(&base, &cleanup).unwrap());
    assert!(!dir.exists());
    assert!(!base.join("signout-pending.json").exists());
    assert!(!base.join("session.json").exists());
    // Nothing left to finish on the launch after that.
    assert!(!finish_unfinished_cleanup(&base, &cleanup).unwrap());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn cleanup_never_removes_another_accounts_saved_session() {
    let base = temp_base("other-session");
    let store = MemoryStore::default();
    let forget = Forget::ok();
    let cancel = forget_fn(&forget);
    let cleanup = Cleanup {
        tokens: &store,
        forget: &cancel,
    };
    std::fs::write(
        base.join("session.json"),
        br#"{"account":{"id":"user_bo","email":null,"name":null}}"#,
    )
    .unwrap();

    remove_account_data(&base, &cleanup, "user_ana").unwrap();

    assert!(base.join("session.json").exists(), "bo's session stays");
    assert_eq!(*store.deleted.lock().unwrap(), vec!["user_ana".to_string()]);
    assert!(!base.join("signout-pending.json").exists());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn the_open_profile_swaps_only_between_runs_and_a_completed_focus_closes_its_gap() {
    let base = temp_base("switch");
    let local = local_profile(&base);
    let ana = account_profile(&base, "user_ana");
    let (mut engine, alerts) = open_profile(&local, T0).unwrap();
    assert!(alerts.is_empty());
    engine.start_focus(T0, None).unwrap();

    let err = switch_profile(&mut engine, &ana, T0 + 10 * MIN).unwrap_err();
    assert!(matches!(err, CommandError::NotAllowed(_)), "{err:?}");
    run(&mut engine, T0, T0 + 25 * MIN);
    // A finished focus still waiting for its break may swap; the gap closes at the swap.
    let now = T0 + 27 * MIN;
    assert_eq!(engine.snapshot(now).unwrap().profile, "local");
    switch_profile(&mut engine, &ana, now).unwrap();
    assert_eq!(
        engine.snapshot(now).unwrap().profile,
        profile_key("user_ana")
    );

    // The person's data in the local profile keeps the finished Pomodoro and the closed gap.
    let reopened = Engine::open(&database(&local), now).unwrap();
    let week = reopened
        .history(&work_time_core::engine::local_day(T0), now)
        .unwrap();
    let focus = week
        .selected
        .entries
        .iter()
        .find(|e| e.kind == "focus")
        .unwrap();
    assert_eq!(focus.outcome, Some("completed"));
    assert_eq!(
        focus.max_extra_min,
        Some(2),
        "the gap closed at the swap, 2 min on"
    );

    // The account profile opened its own fresh database.
    let snap = engine.snapshot(now).unwrap();
    assert_eq!(snap.phase, "idle");
    assert_eq!(snap.tasks.len(), 0);
    assert_eq!(snap.today.pomodoros, 0);
    assert_eq!(snap.profile, ana.file_name().unwrap().to_string_lossy());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_break_blocks_the_swap_and_the_idle_phases_do_not() {
    let base = temp_base("blockers");
    let (mut engine, _) = open_profile(&local_profile(&base), T0).unwrap();
    engine.start_focus(T0, None).unwrap();
    run(&mut engine, T0, T0 + 25 * MIN + SEC);
    assert_eq!(engine.snapshot(T0 + 26 * MIN).unwrap().phase, "focusOver");
    engine.start_break(T0 + 26 * MIN).unwrap();
    let at_break = T0 + 27 * MIN;
    let err =
        switch_profile(&mut engine, &account_profile(&base, "user_bo"), at_break).unwrap_err();
    assert!(matches!(err, CommandError::NotAllowed(_)));
    assert_eq!(engine.snapshot(at_break).unwrap().phase, "break");

    let idle = Engine::open_in_memory(T0).unwrap();
    assert_eq!(switch_blocker(&idle.phase().unwrap()), None);
    assert!(switch_blocker(&work_time_core::model::Phase::GapPending {
        session_id: "s".into(),
        task_id: None,
        started_at: T0,
        paused_ms: 0,
        deadline: T0 + 25 * MIN,
        gap_start: T0 + 10 * MIN,
        gap_end: T0 + 11 * MIN,
    })
    .is_some());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn opening_a_profile_creates_its_folder_and_silences_an_overdue_break() {
    let base = temp_base("open");
    let dir = account_profile(&base, "user_new");
    assert!(!dir.exists());
    let (mut e, opened) = open_profile(&dir, T0).unwrap();
    assert!(opened.is_empty());
    assert!(database(&dir).exists());
    assert_eq!(e.profile(), profile_key("user_new"));

    e.start_focus(T0, None).unwrap();
    run(&mut e, T0, T0 + 25 * MIN);
    e.start_break(T0 + 25 * MIN).unwrap();
    drop(e);

    // The app was closed for a while: the break ended silently, with no alert.
    let (mut reopened, alerts) = open_profile(&dir, T0 + 40 * MIN).unwrap();
    assert!(
        alerts.is_empty(),
        "no alert for a break that ended while closed"
    );
    assert_eq!(reopened.snapshot(T0 + 40 * MIN).unwrap().phase, "breakOver");
    assert!(reopened.tick(T0 + 40 * MIN + SEC).unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn reopening_after_a_missed_quiet_reminder_hands_that_alert_to_the_caller_once() {
    let base = temp_base("reopen-reminder");
    let dir = account_profile(&base, "user_ana");
    let (mut e, opened) = open_profile(&dir, T0).unwrap();
    assert!(opened.is_empty());
    e.start_focus(T0, None).unwrap();
    run(&mut e, T0, T0 + 25 * MIN);
    assert_eq!(e.snapshot(T0 + 25 * MIN).unwrap().phase, "focusOver");
    drop(e);

    // Reopened at 31:00, after the +5:00 quiet reminder came due while the app was closed.
    let reopen = T0 + 31 * MIN;
    let (mut e, alerts) = open_profile(&dir, reopen).unwrap();
    assert!(
        matches!(alerts.as_slice(), [Alert::Reminder { .. }]),
        "launch hands the due reminder to the caller: {alerts:?}"
    );
    let snap = e.snapshot(reopen).unwrap();
    assert_eq!((snap.phase, snap.badge), ("focusOver", true));

    // It was claimed at launch: the next tick and a retried launch never repeat it.
    assert!(e.tick(reopen + SEC).unwrap().is_empty());
    assert!(e.tick(reopen + 2 * SEC).unwrap().is_empty());
    assert!(
        e.launch(reopen + 3 * SEC).unwrap().is_empty(),
        "a second launch returns nothing new"
    );
    assert!(e.snapshot(reopen + 3 * SEC).unwrap().badge);
    let _ = std::fs::remove_dir_all(&base);
}
