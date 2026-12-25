//! Quitting during a focus asks first, in the main window, and the keyboard can answer.

mod support;

use rune::{
    App as RuneApp, AppSpec, Cx, El, Env, Key, KeyEvent, Mods, QuitReason, Runtime, Tx, col, text,
};
use support::{App, Rig, T0};
use wt_shell::lifecycle;
use wt_shell::timer::TrayAction;

fn main_view(s: &App, cx: &mut Cx<App>) -> El {
    let mut root = col().key("main").w_full().h_full().child(text("Today"));
    if let Some(prompt) = wt_shell::quit::prompt(s, cx) {
        root = root.child(prompt);
    }
    root
}

fn on_key(s: &mut App, key: &KeyEvent, _: &mut Tx) -> bool {
    wt_shell::quit::on_key(s, key)
}

fn window(rig: &Rig) -> Runtime<App> {
    let spec = AppSpec {
        on_key: Some(on_key),
        ..AppSpec::new("Work Time", (720.0, 520.0), App::default, main_view)
    };
    let mut rt = RuneApp::new(spec).headless_runtime((720.0, 520.0), Env::new(false, 2.0));
    rig.attach(&mut rt.state);
    settle(&mut rt);
    rt
}

fn settle(rt: &mut Runtime<App>) {
    for _ in 0..12 {
        rt.step_headless(1.0 / 60.0);
    }
}

fn ask_to_quit(rt: &mut Runtime<App>, rig: &Rig) {
    let answer = lifecycle::on_quit_request(&mut rt.state, QuitReason::User, &mut Tx::default());
    assert_eq!(answer, rune::QuitResponse::Defer);
    assert_eq!(
        rig.windows.asked_quit_at_least(1),
        1,
        "the timer asks first during a focus"
    );
    // What `RuneDesktop::ask_quit` does through the app handle.
    rt.state.shell.quit_prompt = true;
    rt.invalidate();
    settle(rt);
}

#[test]
fn quitting_during_a_focus_shows_the_question_with_keep_focusing_ready_for_return() {
    let rig = Rig::start("quit-prompt", T0);
    rig.timer.tray(TrayAction::Primary);
    rig.until(|s| s.phase == "focus");
    let mut rt = window(&rig);
    ask_to_quit(&mut rt, &rig);
    let dialog = rt
        .find_by_role("alertdialog", "Quit and end this focus?")
        .expect("asks first");
    assert!(!dialog.label.unwrap_or_default().is_empty());
    assert!(rt.find_by_role("button", "Quit").is_ok());
    let keep = rt.find_by_role("button", "Keep focusing").unwrap();
    assert!(keep.focused, "the safe answer has focus");

    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    });
    settle(&mut rt);
    assert!(!rt.state.shell.quit_prompt, "Return keeps focusing");
    assert!(
        rt.find_by_role("alertdialog", "Quit and end this focus?")
            .is_err()
    );
    rig.stop();
}

#[test]
fn escape_keeps_focusing() {
    let rig = Rig::start("quit-esc", T0);
    rig.timer.tray(TrayAction::Primary);
    rig.until(|s| s.phase == "focus");
    let mut rt = window(&rig);
    ask_to_quit(&mut rt, &rig);
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    settle(&mut rt);
    assert!(!rt.state.shell.quit_prompt);
    rig.stop();
}
