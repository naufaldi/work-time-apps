//! NAU-386: the Scene landscape is a saved view choice. Switching it mid-session changes only
//! what Scene draws, never the countdown, the to-do on the clock or Today's list.
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use work_time_core::engine::Engine;
use work_time_core::model::CommandError;

const MIN: i64 = 60_000;
const SEC: i64 = 1_000;
// 2026-12-14 09:00:00 UTC
const T0: i64 = 1_797_238_800_000;

/// Ticks every second like the scheduler does, so no stretch looks like the computer slept.
fn run(e: &mut Engine, from: i64, to: i64) {
    let mut t = from + SEC;
    while t <= to {
        e.tick(t).unwrap();
        t += SEC;
    }
}

static N: AtomicU32 = AtomicU32::new(0);

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn profile_dir() -> Dir {
    let dir = std::env::temp_dir().join(format!(
        "wt-scenery-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    Dir(dir)
}

#[test]
fn a_new_profile_shows_the_hills() {
    let e = Engine::open_in_memory(T0).unwrap();
    assert_eq!(e.snapshot(T0).unwrap().scenery, "hills");
}

#[test]
fn switching_scenery_during_a_running_focus_keeps_the_session_and_list() {
    let mut e = Engine::open_in_memory(T0).unwrap();
    let write = e
        .task_create(T0, "Write the weekly update", Some(2))
        .unwrap();
    e.task_create(T0, "Clear the inbox", None).unwrap();
    e.start_focus(T0, Some(write.clone())).unwrap();
    let at = T0 + 7 * MIN;
    run(&mut e, T0, at);
    let before = e.snapshot(at).unwrap();
    assert_eq!(before.phase, "focus");
    assert_eq!(before.deadline_ms, Some(T0 + 25 * MIN));

    e.set_scenery("coast").unwrap();
    let after = e.snapshot(at).unwrap();

    assert_eq!(after.scenery, "coast");
    assert_eq!(after.phase, "focus");
    assert_eq!(after.deadline_ms, Some(T0 + 25 * MIN));
    assert_eq!(after.remaining_ms, Some(18 * MIN));
    assert_eq!(after.session_id, before.session_id);
    assert_eq!(after.task_id.as_deref(), Some(write.as_str()));
    assert_eq!(after.task_title.as_deref(), Some("Write the weekly update"));
    assert_eq!(after.tasks, before.tasks);
    assert_eq!(after.today, before.today);

    e.set_scenery("pines").unwrap();
    run(&mut e, at, T0 + 25 * MIN);
    let done = e.snapshot(T0 + 25 * MIN).unwrap();
    assert_eq!(done.phase, "focusOver");
    assert_eq!(done.today.pomodoros, 1);
    assert_eq!(done.scenery, "pines");
}

#[test]
fn switching_scenery_while_paused_keeps_the_time_left() {
    let mut e = Engine::open_in_memory(T0).unwrap();
    e.start_focus(T0, None).unwrap();
    run(&mut e, T0, T0 + 4 * MIN);
    e.pause(T0 + 4 * MIN).unwrap();
    run(&mut e, T0 + 4 * MIN, T0 + 9 * MIN);
    e.set_scenery("pines").unwrap();
    let s = e.snapshot(T0 + 9 * MIN).unwrap();
    assert!(s.paused);
    assert_eq!(s.deadline_ms, None);
    assert_eq!(s.remaining_ms, Some(21 * MIN));
}

#[test]
fn the_choice_is_still_there_after_the_profile_is_reopened() {
    let dir = profile_dir();
    let db = dir.0.join("work-time.db");
    {
        let mut e = Engine::open(&db, T0).unwrap();
        e.set_scenery("pines").unwrap();
    }
    let e = Engine::open(&db, T0 + MIN).unwrap();
    assert_eq!(e.snapshot(T0 + MIN).unwrap().scenery, "pines");
}

#[test]
fn an_unknown_scenery_is_refused_and_the_current_one_stays() {
    let mut e = Engine::open_in_memory(T0).unwrap();
    e.set_scenery("coast").unwrap();
    let err = e.set_scenery("volcano").unwrap_err();
    assert!(matches!(err, CommandError::Invalid(_)), "{err:?}");
    assert_eq!(e.snapshot(T0).unwrap().scenery, "coast");
}
