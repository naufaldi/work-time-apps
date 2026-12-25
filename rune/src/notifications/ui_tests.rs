//! The bell as a person uses it in the native window, driven headless over the real
//! [`Notifications`] service with a recorder standing in for the OS. Expected words come from
//! the product rules.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use rune::{Cx, El, Env, Runtime, col, row};
use rune_notify::Permission;
use work_time_core::notify::NotifyPrefs;

use super::tests::{FakeOs, idle, tempdir};
use super::{Host, Notifications, NotifyState};

struct App {
    notify: NotifyState,
}

impl Host for App {
    fn notifications(&self) -> &NotifyState {
        &self.notify
    }
    fn notifications_mut(&mut self) -> &mut NotifyState {
        &mut self.notify
    }
}

fn view(s: &App, cx: &mut Cx<App>) -> El {
    let ui = wt_ui::Ui::install(cx);
    let mut layer = Vec::new();
    let bar = row()
        .w_full()
        .justify_end()
        .px(24.0)
        .py(12.0)
        .child(super::bell(s, &ui, &mut layer));
    wt_ui::with_layer(col().w_full().h_full().child(bar), layer)
}

fn window(n: &Notifications) -> Runtime<App> {
    let app = App {
        notify: NotifyState::new(n.clone()),
    };
    idle(n);
    let mut rt = Runtime::new(app, view, (1000.0, 640.0), Env::new(false, 1.0));
    settle(&mut rt);
    rt
}

fn settle(rt: &mut Runtime<App>) {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        super::sync(&mut rt.state.notify);
        rt.step_headless(1.0 / 60.0);
        rt.settle_all();
        rt.step_headless(1.0 / 60.0);
        if rt.state.notify.live().is_idle() {
            super::sync(&mut rt.state.notify);
            rt.step_headless(1.0 / 60.0);
            rt.settle_all();
            rt.step_headless(1.0 / 60.0);
            return;
        }
        assert!(
            Instant::now() < end,
            "the notifications worker never finished"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn click(rt: &mut Runtime<App>, role: &str, name: &str) {
    rt.find_by_role(role, name)
        .unwrap_or_else(|e| panic!("no {role} {name:?} on screen: {e:?}"));
    rt.click_by_role(role, name);
    settle(rt);
}

fn shown(rt: &Runtime<App>, role: &str, name: &str) -> bool {
    rt.elements().into_iter().any(|e| {
        e.role == role && !e.exiting && e.accessible_name.or(e.label).as_deref() == Some(name)
    })
}

fn status(rt: &Runtime<App>) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("notify/status") && !e.exiting)
        .and_then(|e| e.accessible_name.or(e.label))
}

fn notice(rt: &Runtime<App>) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("notify/notice") && !e.exiting)
        .and_then(|e| e.accessible_name.or(e.label))
}

/// Whether a screen reader hears the switch as on.
fn switch_on(rt: &Runtime<App>) -> bool {
    fn walk(v: &rune::rune_json::Value) -> Option<rune::rune_json::Value> {
        if v["role"] == "switch"
            && (v["name"] == "Desktop notifications" || v["label"] == "Desktop notifications")
        {
            return Some(v.clone());
        }
        v["children"].as_array()?.iter().find_map(walk)
    }
    let node = walk(&rt.accessibility_json()).expect("the switch is on screen");
    node["states"]
        .as_array()
        .is_some_and(|a| a.iter().any(|s| s == "checked"))
}

#[test]
fn the_bell_opens_the_panel_turns_alerts_off_and_sends_a_test() {
    let d = tempdir::new("ui-bell");
    let os = FakeOs::allowing();
    let n = Notifications::new(&d.0, os.clone(), "other");
    let mut rt = window(&n);

    assert!(shown(&rt, "button", "Notifications"));
    assert!(
        !shown(&rt, "switch", "Desktop notifications"),
        "closed at first"
    );
    click(&mut rt, "button", "Notifications");
    assert!(shown(&rt, "heading", "Notifications"));
    assert!(switch_on(&rt), "on by default, no sign-in needed");
    assert_eq!(
        status(&rt).as_deref(),
        Some("This system allows Work Time's notifications.")
    );
    for item in [
        "Focus starts, and focus ends with the break due",
        "A quiet reminder 5 minutes after focus ends",
        "Break starts and break ends",
        "Water reminders, as set in Water",
    ] {
        assert!(shown(&rt, "listitem", item), "lists {item:?}");
    }

    click(&mut rt, "button", "Send a test");
    assert_eq!(os.titles(), ["Notifications are on"]);
    assert_eq!(
        notice(&rt).as_deref(),
        Some("Test sent. If nothing appeared, check notification settings.")
    );

    click(&mut rt, "switch", "Desktop notifications");
    assert!(!switch_on(&rt));
    assert_eq!(
        status(&rt).as_deref(),
        Some("Off. The tray badge, the dial and the cards in the app still show each moment.")
    );
    assert!(
        !shown(&rt, "button", "Send a test"),
        "nothing to test while off"
    );
    assert!(!NotifyPrefs::load(&d.0).enabled(), "saved on this computer");

    rt.key(rune::KeyEvent {
        key: rune::Key::Escape,
        mods: rune::Mods::default(),
    });
    settle(&mut rt);
    assert!(
        !shown(&rt, "switch", "Desktop notifications"),
        "Escape closes the panel"
    );
    let again = App {
        notify: NotifyState::new(Notifications::new(&d.0, os.clone(), "other")),
    };
    idle(again.notify.live());
    let mut rt = Runtime::new(again, view, (1000.0, 640.0), Env::new(false, 1.0));
    settle(&mut rt);
    click(&mut rt, "button", "Notifications");
    assert!(!switch_on(&rt), "still off after a relaunch");
}

#[test]
fn a_blocked_system_marks_the_bell_and_offers_its_settings() {
    let d = tempdir::new("ui-blocked");
    let os = FakeOs::blocking(Permission::Denied);
    let n = Notifications::new(&d.0, os.clone(), "windows");
    let mut rt = window(&n);

    assert!(
        shown(&rt, "button", "Notifications: blocked"),
        "the bell names the block before it's opened"
    );
    click(&mut rt, "button", "Notifications: blocked");
    assert_eq!(
        status(&rt).as_deref(),
        Some(
            "Windows turned notifications off for Work Time. The tray badge, the dial and the cards in the app still show each moment."
        )
    );
    assert!(!shown(&rt, "button", "Send a test"));
    click(&mut rt, "button", "Open notification settings");
    assert_eq!(os.settings_opened.load(Ordering::SeqCst), 1);

    *os.answer.lock().unwrap() = Some(Permission::Allowed);
    os.accept.store(true, Ordering::SeqCst);
    super::on_window_focus(&mut rt.state, true);
    settle(&mut rt);
    assert!(
        shown(&rt, "button", "Notifications"),
        "allowed in Settings: coming back clears the block"
    );
    assert_eq!(
        status(&rt).as_deref(),
        Some("Windows allows Work Time's notifications.")
    );
}

#[test]
fn returning_to_the_window_keeps_the_panel_usable_and_its_last_result() {
    let d = tempdir::new("ui-return");
    let os = FakeOs::allowing();
    let n = Notifications::new(&d.0, os.clone(), "windows");
    let mut rt = window(&n);
    click(&mut rt, "button", "Notifications");
    click(&mut rt, "button", "Send a test");
    let sent = notice(&rt);
    assert!(sent.is_some());

    super::on_window_focus(&mut rt.state, true);
    settle(&mut rt);
    assert_eq!(notice(&rt), sent, "coming back keeps the test's result");

    let slow_system = os.answering.lock().unwrap();
    super::on_window_focus(&mut rt.state, true);
    super::sync(&mut rt.state.notify);
    rt.step_headless(1.0 / 60.0);
    rt.click_by_role("switch", "Desktop notifications");
    drop(slow_system);
    settle(&mut rt);
    assert!(
        !n.enabled(),
        "the click that came back to the window counts"
    );
    assert!(!switch_on(&rt));
}

#[test]
fn returning_from_settings_shows_the_newer_answer_when_both_reads_overlap() {
    fn wait_for_answers(os: &FakeOs, count: usize) {
        let end = Instant::now() + Duration::from_secs(10);
        while os.answered.load(Ordering::SeqCst) < count {
            assert!(Instant::now() < end, "the system was never asked");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    let d = tempdir::new("ui-overlap");
    let os = FakeOs::blocking(Permission::Denied);
    let n = Notifications::new(&d.0, os.clone(), "windows");
    let mut rt = window(&n);
    click(&mut rt, "button", "Notifications: blocked");
    let before = os.answered.load(Ordering::SeqCst);

    let stalled = os.dnd_answering.lock().unwrap();
    rt.click_by_role("button", "Open notification settings");
    wait_for_answers(&os, before + 1);
    *os.answer.lock().unwrap() = Some(Permission::Allowed);
    super::on_window_focus(&mut rt.state, true);
    wait_for_answers(&os, before + 2);
    drop(stalled);
    settle(&mut rt);
    assert_eq!(
        status(&rt).as_deref(),
        Some("Windows allows Work Time's notifications.")
    );
}

#[test]
fn do_not_disturb_says_why_windows_alerts_are_silent() {
    let d = tempdir::new("ui-dnd");
    let os = FakeOs::allowing();
    os.dnd.store(true, Ordering::SeqCst);
    let n = Notifications::new(&d.0, os.clone(), "windows");
    let mut rt = window(&n);

    click(&mut rt, "button", "Notifications");
    assert_eq!(
        status(&rt).as_deref(),
        Some(
            "Do not disturb is on in Windows. Alerts show no banner and make no sound unless Work Time is a priority app."
        )
    );
    click(&mut rt, "button", "Send a test");
    assert_eq!(
        notice(&rt).as_deref(),
        Some("Test sent. With Do not disturb on, look for it in Windows' notification center.")
    );
    click(&mut rt, "button", "Open notification settings");
    assert_eq!(os.settings_opened.load(Ordering::SeqCst), 1);

    os.dnd.store(false, Ordering::SeqCst);
    super::on_window_focus(&mut rt.state, true);
    settle(&mut rt);
    assert_eq!(
        status(&rt).as_deref(),
        Some("Windows allows Work Time's notifications."),
        "turned off in Windows: coming back clears the warning"
    );
    click(&mut rt, "button", "Send a test");
    assert_eq!(
        notice(&rt).as_deref(),
        Some("Test sent. If nothing appeared, check notification settings.")
    );
}

#[test]
fn macos_not_yet_asked_offers_the_prompt() {
    let d = tempdir::new("ui-ask");
    let os = FakeOs::allowing();
    *os.answer.lock().unwrap() = Some(Permission::NotDetermined);
    let n = Notifications::new(&d.0, os.clone(), "macos");
    let mut rt = window(&n);
    click(&mut rt, "button", "Notifications: blocked");
    assert_eq!(
        status(&rt).as_deref(),
        Some("macOS hasn't been asked yet. Allow notifications to see them.")
    );
    *os.answer.lock().unwrap() = Some(Permission::Allowed);
    click(&mut rt, "button", "Allow notifications");
    assert_eq!(os.asked.load(Ordering::SeqCst), 1);
    assert_eq!(
        status(&rt).as_deref(),
        Some("macOS allows Work Time's notifications.")
    );
}
