//! The mini window as a person uses it: what it shows in each phase, the one button by mouse and
//! keyboard, Open app, and the On top switch, over a real timer.

mod support;

use rune::{App as RuneApp, AppSpec, Env, Key, KeyEvent, Mods, Runtime};
use support::{App, MIN, Rig, T0};
use wt_shell::Published;
use wt_shell::desktop::MINI_SIZE;
use wt_shell::timer::TrayAction;

fn mini(rig: &Rig) -> Runtime<App> {
    let spec = AppSpec::new(
        "Work Time · mini",
        MINI_SIZE,
        App::default,
        wt_shell::mini::view::<App>,
    );
    let mut rt = RuneApp::new(spec).headless_runtime(MINI_SIZE, Env::new(false, 2.0));
    rig.attach(&mut rt.state);
    rt.state.shell.receive(Published::Snapshot(Box::new(
        rig.timer.apply_wait(|_, _| Ok(Vec::new())).unwrap(),
    )));
    let _ = rig.next();
    rt.set_wall_time(
        std::time::UNIX_EPOCH
            + std::time::Duration::from_millis(
                rig.clock.0.load(std::sync::atomic::Ordering::SeqCst) as u64,
            ),
    );
    settle(&mut rt);
    rt
}

fn settle(rt: &mut Runtime<App>) {
    for _ in 0..12 {
        rt.step_headless(1.0 / 60.0);
    }
}

/// Takes the timer's next publication into the window, as the running app does.
fn update(
    rt: &mut Runtime<App>,
    rig: &Rig,
    until: impl Fn(&work_time_core::model::Snapshot) -> bool,
) {
    let s = rig.until(until);
    rt.state.shell.receive(Published::Snapshot(Box::new(s)));
    rt.invalidate();
    settle(rt);
}

fn text_of(rt: &Runtime<App>, key: &str) -> String {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .and_then(|e| e.text)
        .unwrap_or_default()
}

fn has(rt: &Runtime<App>, key: &str) -> bool {
    rt.elements().iter().any(|e| e.key.as_deref() == Some(key))
}

fn focused(rt: &Runtime<App>) -> String {
    rt.elements()
        .into_iter()
        .find(|e| e.focused)
        .and_then(|e| e.label)
        .unwrap_or_default()
}

fn press_key(rt: &mut Runtime<App>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    settle(rt);
}

#[test]
fn idle_shows_ready_a_stopped_clock_and_start_focus() {
    let rig = Rig::start("mini-idle", T0);
    let rt = mini(&rig);
    assert!(rt.find_by_role("button", "Start focus").is_ok());
    assert!(rt.find_by_role("button", "Open app").is_ok());
    assert!(rt.find_by_role("switch", "On top").is_ok());
    assert_eq!(text_of(&rt, "mini/time"), "25:00");
    assert_eq!(text_of(&rt, "mini/task"), "No focus running");
    rig.stop();
}

#[test]
fn clicking_start_focus_runs_the_clock_and_the_button_becomes_pause() {
    let rig = Rig::start("mini-click", T0);
    let mut rt = mini(&rig);
    rt.click_by_role("button", "Start focus");
    settle(&mut rt);
    update(&mut rt, &rig, |s| s.phase == "focus");
    assert!(rt.find_by_role("button", "Pause").is_ok());
    assert_eq!(text_of(&rt, "mini/task"), "Untitled");
    assert_eq!(text_of(&rt, "mini/time"), "25:00");

    let s = rig.awake_for(7 * MIN);
    rt.state.shell.receive(Published::Snapshot(Box::new(s)));
    rt.set_wall_time(
        std::time::UNIX_EPOCH + std::time::Duration::from_millis((T0 + 7 * MIN) as u64),
    );
    rt.invalidate();
    settle(&mut rt);
    assert_eq!(text_of(&rt, "mini/time"), "18:00");
    rig.stop();
}

#[test]
fn a_double_click_is_one_action_so_pause_is_not_undone() {
    let rig = Rig::start("mini-double", T0);
    rig.timer.tray(TrayAction::Primary);
    let mut rt = mini(&rig);
    update(&mut rt, &rig, |s| s.phase == "focus");
    rt.click_by_role("button", "Pause");
    rt.step_headless(1.0 / 60.0);
    // The pause lands and the button relabels to Resume before the second click of the double
    // click, 0.1 s after the first.
    let paused = rig.until(|s| s.paused);
    rt.state
        .shell
        .receive(Published::Snapshot(Box::new(paused)));
    rt.invalidate();
    rt.step_headless(0.05);
    assert!(rt.find_by_role("button", "Resume").is_ok());
    rt.click("mini/primary");
    rt.step_headless(0.05);
    rig.timer.reconcile();
    let s = rig.next();
    assert!(s.paused, "one gesture, one action");
    rig.stop();
}

#[test]
fn a_click_on_pause_after_the_tray_paused_does_not_resume() {
    let rig = Rig::start("mini-stale", T0);
    rig.timer.tray(TrayAction::Primary);
    let mut rt = mini(&rig);
    update(&mut rt, &rig, |s| s.phase == "focus");
    assert!(rt.find_by_role("button", "Pause").is_ok());
    // The tray pauses; the snapshot reaches the state before the window repaints.
    rig.timer.tray(TrayAction::Primary);
    let paused = rig.until(|s| s.paused);
    rt.state
        .shell
        .receive(Published::Snapshot(Box::new(paused)));
    // Clicked where the window still draws Pause, with no frame in between.
    let (x, y) = rt.find("mini/primary").unwrap();
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.step_headless(1.0 / 60.0);
    rig.timer.reconcile();
    let s = rig.next();
    assert!(
        s.paused,
        "the click asked to pause what is already paused, so nothing changes"
    );
    rig.stop();
}

#[test]
fn the_keyboard_reaches_every_control_and_space_or_return_presses_it() {
    let rig = Rig::start("mini-keys", T0);
    let mut rt = mini(&rig);
    press_key(&mut rt, Key::Tab);
    assert_eq!(focused(&rt), "On top");
    press_key(&mut rt, Key::Tab);
    assert_eq!(focused(&rt), "Start focus");
    press_key(&mut rt, Key::Text(" ".into()));
    update(&mut rt, &rig, |s| s.phase == "focus");
    assert!(rt.find_by_role("button", "Pause").is_ok());

    press_key(&mut rt, Key::Tab);
    assert_eq!(focused(&rt), "Open app");
    press_key(&mut rt, Key::Enter);
    assert_eq!(
        rig.windows.shown_at_least(1),
        1,
        "Return on Open app shows the main window"
    );
    rig.stop();
}

#[test]
fn on_top_is_saved_for_this_computer_and_applied_to_the_window() {
    let rig = Rig::start("mini-top", T0);
    let mut rt = mini(&rig);
    rt.click_by_role("switch", "On top");
    settle(&mut rt);
    assert!(rt.state.shell.mini.always_on_top);
    assert_eq!(*rig.windows.on_top.lock().unwrap(), vec![true]);
    let saved = std::fs::read_to_string(rig.dir.join("mini-window.json")).unwrap();
    assert_eq!(saved, r#"{"alwaysOnTop":true}"#);
    assert!(
        work_time_core::mini::MiniPrefs::load(&rig.dir)
            .view()
            .always_on_top,
        "restored next launch"
    );
    rig.stop();
}

#[test]
fn a_break_shows_its_countdown_with_the_button_disabled() {
    let rig = Rig::start("mini-break", T0);
    rig.timer.tray(TrayAction::Primary);
    rig.until(|s| s.phase == "focus");
    rig.awake_for(25 * MIN);
    let mut rt = mini(&rig);
    assert_eq!(rt.state.shell.snapshot.as_ref().unwrap().phase, "focusOver");
    assert!(rt.find_by_role("button", "Start 5-minute break").is_ok());
    assert!(text_of(&rt, "mini/done").starts_with("25 min complete · finished "));
    rt.click_by_role("button", "Start 5-minute break");
    settle(&mut rt);
    update(&mut rt, &rig, |s| s.phase == "break");
    assert_eq!(text_of(&rt, "mini/task"), "Stand up, look far away");
    let button = rt.find_by_role("button", "On break").unwrap();
    assert!(button.disabled, "a break runs its full 5 minutes");
    assert!(has(&rt, "mini/primary"));
    rig.stop();
}
