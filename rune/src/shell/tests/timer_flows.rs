//! One timer behind every surface: the tray, the mini window, a wake from sleep and quit all
//! change the same run, and alerts the engine claimed reach the notification adapter once.

mod support;

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use rune::{PowerEvent, QuitReason, QuitResponse, Tx};
use support::{App, MIN, Rig, T0, temp_dir};
use work_time_core::commands::{self, TaskCreateArgs};
use work_time_core::engine::Engine;
use work_time_core::mini::PrimaryAction;
use work_time_core::model::Phase;
use work_time_core::profile;
use wt_shell::lifecycle;
use wt_shell::timer::TrayAction;

#[test]
fn a_reported_refusal_refreshes_but_a_synchronous_error_only_answers_the_caller() {
    let rig = Rig::start("refusal", T0);
    let refused = rig.timer.outcome_answer(|e, now| {
        commands::task_create(
            e,
            now,
            TaskCreateArgs {
                title: String::new(),
                estimate: None,
            },
        )
    });
    assert!(refused.is_err());
    rig.clock.advance(MIN);
    rig.timer.apply_outcome(|_, _| None);
    rig.timer.read_wait(|_, _| ()).unwrap();
    let mut refreshed = false;
    for publication in rig.inbox.try_iter() {
        let wt_shell::Published::Snapshot(snapshot) = publication else {
            panic!("the refusal was reported twice");
        };
        refreshed |= snapshot.now_ms == T0 + MIN;
    }
    assert!(refreshed);
    rig.stop();
}

#[test]
fn a_command_publishes_its_answer_and_the_next_tick_sees_a_concurrent_edit() {
    let rig = Rig::start("concurrent-edit", T0);
    let db = profile::database(&profile::local_profile(&rig.dir));
    let mut other = Engine::open(&db, T0).unwrap();
    let answer = rig
        .timer
        .outcome_answer(move |e, now| {
            let out = commands::task_create(
                e,
                now,
                TaskCreateArgs {
                    title: "Local".into(),
                    estimate: None,
                },
            )?;
            other.task_rename(&out.snapshot.tasks[0].id, "Synced")?;
            Ok(out)
        })
        .unwrap();
    assert_eq!(answer.snapshot.tasks[0].title, "Local");
    assert_eq!(rig.until(|s| !s.tasks.is_empty()), answer.snapshot);
    rig.timer.reconcile();
    assert_eq!(rig.next().tasks[0].title, "Synced");
    rig.stop();
}

#[test]
fn the_tray_starts_pauses_and_finishes_the_same_run_the_windows_show() {
    let rig = Rig::start("tray", T0);
    assert_eq!(rig.tray.view().primary, ("Start focus", true));
    assert_eq!(rig.tray.view().secondary, ("Finish now (partial)", false));

    rig.timer.tray(TrayAction::Primary);
    let s = rig.until(|s| s.phase == "focus");
    assert!(!s.paused);
    assert_eq!(rig.tray.view().title, "25:00");
    assert_eq!(rig.tray.view().primary, ("Pause", true));

    rig.clock.advance(MIN);
    rig.timer.tray(TrayAction::Primary);
    let s = rig.until(|s| s.paused);
    assert_eq!(s.remaining_ms, Some(24 * MIN));
    assert_eq!(rig.tray.view().title, "Paused 24:00");
    assert_eq!(rig.tray.view().primary, ("Resume", true));

    rig.timer.tray(TrayAction::Secondary);
    let s = rig.until(|s| s.phase != "focus");
    assert_eq!(s.phase, "idle");
    assert_eq!(rig.tray.view().tooltip, "Work Time · ready");
    rig.stop();
}

#[test]
fn focus_done_in_the_tray_offers_the_break_and_brings_the_main_window_forward() {
    let rig = Rig::start("done", T0);
    rig.timer.tray(TrayAction::Primary);
    rig.until(|s| s.phase == "focus");
    rig.awake_for(25 * MIN);
    rig.until(|s| s.phase == "focusOver");
    let view = rig.tray.view();
    assert!(view.title.starts_with("Done "), "{}", view.title);
    assert_eq!(view.primary, ("Start 5-minute break", true));
    assert_eq!(view.secondary, ("Start next focus", true));

    rig.timer.tray(TrayAction::Primary);
    rig.until(|s| s.phase == "break");
    assert_eq!(
        rig.windows.shown_at_least(1),
        1,
        "Start break from the tray shows the main window"
    );
    assert_eq!(rig.tray.view().primary, ("On break", false));
    let keys = rig.alerts.keys();
    assert!(
        keys.iter().any(|k| k.starts_with("focus-start:")),
        "{keys:?}"
    );
    assert!(
        keys.iter().any(|k| k.starts_with("focus-done:")),
        "{keys:?}"
    );
    assert!(
        keys.iter().any(|k| k.starts_with("break-start:")),
        "{keys:?}"
    );
    rig.stop();
}

#[test]
fn a_stale_or_double_mini_click_never_starts_a_second_run_or_undoes_a_pause() {
    let rig = Rig::start("stale", T0);
    rig.timer.mini_primary(PrimaryAction::StartFocus);
    let first = rig.until(|s| s.phase == "focus");
    rig.clock.advance(1_000);
    // The tray paused it; the mini still showed Start focus, then Pause.
    rig.timer.mini_primary(PrimaryAction::StartFocus);
    rig.timer.mini_primary(PrimaryAction::Pause);
    rig.timer.mini_primary(PrimaryAction::Pause);
    let s = rig.until(|s| s.paused);
    assert_eq!(s.session_id, first.session_id, "still the same run");
    rig.timer.reconcile();
    let s = rig.next();
    assert!(s.paused, "the second Pause did not resume it");
    assert_eq!(s.session_id, first.session_id);
    rig.stop();
}

#[test]
fn waking_after_a_sleep_longer_than_a_minute_asks_keep_or_discard_everywhere_at_once() {
    let rig = Rig::start("wake", T0);
    let mut app = App::default();
    rig.attach(&mut app);
    rig.timer.tray(TrayAction::Primary);
    rig.until(|s| s.phase == "focus");
    // Asleep: no tick for 10 minutes (the timer thread's own 1 s ticks are also from this clock).
    rig.clock.advance(10 * MIN);
    lifecycle::on_power(
        &mut app,
        PowerEvent::DidWake { user: true },
        &mut Tx::default(),
    );
    let s = rig.until(|s| s.phase == "gapPending");
    assert_eq!(s.away_ms, Some(10 * MIN));
    assert_eq!(rig.tray.view().title, "Away?");
    assert_eq!(rig.tray.view().primary, ("Keep or discard…", true));
    app.shell
        .receive(wt_shell::Published::Snapshot(Box::new(s.clone())));
    assert_eq!(wt_shell::mini::primary(&s).0, "Answer in app");

    rig.timer.mini_primary(PrimaryAction::ShowMain);
    assert_eq!(
        rig.windows.shown_at_least(1),
        1,
        "Answer in app brings the main window forward"
    );
    rig.stop();
}

#[test]
fn quit_during_a_focus_asks_first_and_every_other_phase_quits_at_once() {
    let rig = Rig::start("quit", T0);
    let mut app = App::default();
    rig.attach(&mut app);
    let mut tx = Tx::default();
    assert_eq!(
        lifecycle::on_quit_request(&mut app, QuitReason::User, &mut tx),
        QuitResponse::Defer,
        "the timer decides"
    );
    assert_eq!(rig.windows.quit_now_at_least(1), 1, "idle: quits at once");
    assert_eq!(rig.windows.asked_quit.load(Ordering::SeqCst), 0);

    rig.timer.tray(TrayAction::Primary);
    rig.until(|s| s.phase == "focus");
    lifecycle::on_quit_request(&mut app, QuitReason::User, &mut tx);
    assert_eq!(rig.windows.asked_quit_at_least(1), 1, "focus: asks first");
    assert_eq!(rig.windows.quit_now.load(Ordering::SeqCst), 1);
    assert_eq!(
        lifecycle::on_quit_request(&mut app, QuitReason::SessionEnd, &mut tx),
        QuitResponse::Quit,
        "logging out never waits on the question"
    );

    rig.awake_for(3 * MIN);
    lifecycle::on_quit(&mut app, &mut tx);
    let s = rig.until(|s| s.phase != "focus");
    assert_eq!(s.phase, "idle", "quit ends the focus as partial");
    assert_eq!(s.today.pomodoros, 0);
    rig.stop();
}

#[test]
fn closing_for_an_update_and_starting_a_focus_never_both_happen() {
    let rig = Rig::start("update-first", T0);
    assert!(rig.timer.close_if_resting());
    assert_eq!(rig.windows.quit_now_at_least(1), 1);
    rig.timer.tray(TrayAction::Primary);
    rig.timer.mini_primary(PrimaryAction::StartFocus);
    assert!(
        rig.timer
            .apply_wait(|e, now| e.start_focus(now, None))
            .is_err()
    );
    let phase = rig.timer.read_wait(|e, _| e.phase().unwrap()).unwrap();
    assert_eq!(phase, Phase::Idle, "no focus for the quit to end");
    rig.stop();

    let rig = Rig::start("focus-first", T0);
    rig.timer.tray(TrayAction::Primary);
    assert!(!rig.timer.close_if_resting());
    assert_eq!(rig.windows.quit_now.load(Ordering::SeqCst), 0);
    rig.clock.advance(MIN);
    rig.timer.tray(TrayAction::Primary);
    rig.until(|s| s.paused);
    assert!(!rig.timer.close_if_resting(), "nor during a paused focus");
    rig.stop();
}

#[test]
fn a_quit_while_the_timer_is_busy_still_asks_during_a_focus_and_never_blocks_the_window() {
    let rig = Rig::start("quit-busy", T0);
    let mut app = App::default();
    rig.attach(&mut app);
    rig.timer.tray(TrayAction::Primary);
    rig.until(|s| s.phase == "focus");
    // A slow command holds the timer for 3.3 s (a slow disk, a long export).
    rig.timer.apply(|_, _| {
        std::thread::sleep(Duration::from_millis(3_300));
        Ok(Vec::new())
    });
    let asked_at = Instant::now();
    let answer = lifecycle::on_quit_request(&mut app, QuitReason::User, &mut Tx::default());
    assert!(
        asked_at.elapsed() < Duration::from_millis(200),
        "the window never waits"
    );
    assert_eq!(answer, QuitResponse::Defer);
    assert_eq!(
        rig.windows.asked_quit_at_least(1),
        1,
        "still in focus: asks first"
    );
    assert_eq!(
        rig.windows.quit_now.load(Ordering::SeqCst),
        0,
        "never quit mid-focus"
    );
    rig.stop();
}

#[test]
fn alerts_claimed_at_launch_reach_the_notification_adapter_exactly_once() {
    let dir = temp_dir("launch");
    {
        let (mut engine, _) = profile::open_profile(&profile::local_profile(&dir), T0).unwrap();
        engine.start_focus(T0, None).unwrap();
        let mut t = T0;
        while t < T0 + 25 * MIN {
            t += 30_000;
            engine.tick(t).unwrap();
        }
    }
    // Closed at 25:00 with the focus done; reopened after the +5:00 quiet reminder came due.
    let rig = Rig::start_in(dir.clone(), T0 + 31 * MIN);
    let delivered = rig.alerts.keys();
    assert!(
        delivered.iter().any(|k| k.starts_with("remind:")),
        "the reminder claimed at launch was delivered: {delivered:?}"
    );
    rig.stop();

    let again = Rig::start_in(dir, T0 + 27 * MIN);
    for key in &delivered {
        assert!(!again.alerts.keys().contains(key), "{key} delivered twice");
    }
    again.stop();
}

#[test]
fn data_that_cannot_open_is_told_to_the_person_and_quit_still_quits() {
    let dir = temp_dir("broken");
    let profile_dir = profile::local_profile(&dir);
    std::fs::create_dir_all(profile_dir.parent().unwrap()).unwrap();
    std::fs::write(&profile_dir, b"not a folder").unwrap();
    let (tx, inbox) = std::sync::mpsc::channel();
    let windows = std::sync::Arc::new(support::Windows::default());
    let (service, handle) = wt_shell::timer::TimerService::open(
        move || {
            // Still opening when the person quits.
            std::thread::sleep(Duration::from_millis(200));
            profile::open_profile(&profile_dir, T0)
        },
        support::FakeClock::at(T0).clock(),
        Box::new(support::Alerts::default()),
        Box::new(move |p| {
            let _ = tx.send(p);
        }),
        windows.clone(),
    );
    let mut app = App::default();
    let prefs = std::sync::Arc::new(work_time_core::mini::MiniPrefs::load(&dir));
    app.shell.attach(handle.clone(), windows.clone(), prefs);
    let mut tx = Tx::default();
    assert_eq!(
        lifecycle::on_quit_request(&mut app, QuitReason::User, &mut tx),
        QuitResponse::Defer
    );
    match inbox.recv_timeout(Duration::from_secs(5)).unwrap() {
        wt_shell::Published::Failed(msg) => {
            assert!(msg.starts_with("Work Time couldn't open its data"), "{msg}")
        }
        other => panic!("expected a failure, got {other:?}"),
    }
    assert_eq!(
        windows.quit_now_at_least(1),
        1,
        "the quit asked while opening still quits"
    );
    lifecycle::on_quit_request(&mut app, QuitReason::User, &mut tx);
    assert_eq!(windows.quit_now_at_least(2), 2, "and so does a later one");
    assert_eq!(windows.asked_quit.load(Ordering::SeqCst), 0);
    lifecycle::on_quit(&mut app, &mut tx);
    drop(app);
    drop(handle);
    service.join();
}
