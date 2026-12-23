//! AI limits as a person meets them on Today: the real app over a temp profile and a test
//! clock, with stand-in `codex` and `agy` programs run as real processes. Expected words follow
//! US-301 to US-303.

#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rune::Tx;
use work_time_quota::{Amount, Limit, Tool, capture};
use wt_shell::{Host as _, Published};

use super::copy::tool_view;
use crate::harness::{MIN, Rig, T0, local, temp_dir};
use crate::wiring::AppState;

const CODEX: &str = r#"[ "$1" = app-server ] || exit 9
echo run >> codex-runs
read -r hello; echo '{"id":0,"result":{}}'
read -r ready; read -r ask
echo "{\"id\":1,\"result\":{\"rateLimits\":{\"primary\":{\"usedPercent\":$(cat used),\"windowDurationMins\":300,\"resetsAt\":RESET},\"secondary\":{\"usedPercent\":0,\"windowDurationMins\":10080,\"resetsAt\":null}}}}"
read -r end; exit 0"#;

const AGY: &str = r#"if [ "$1" = --version ]; then echo 1.6.2; exit 0; fi
echo run >> agy-runs
while [ -e hold ]; do sleep 0.05; done
echo '{"command":{"data":{"groups":[{"name":"Gemini Models","buckets":[{"window":"5h","remaining_fraction":0.86}]}]}}}'"#;

fn install(base: &Path, name: &str, body: &str) -> PathBuf {
    let dir = base.join("tools");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    let head = "#!/bin/sh\nPATH=/usr/bin:/bin\ncd \"$(dirname \"$0\")\"\n";
    std::fs::write(&path, format!("{head}{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    dir
}

/// Codex with `used`% of a 5-hour window that resets `minutes` from the start.
fn install_codex(base: &Path, used: u32, minutes: i64) -> PathBuf {
    let reset = ((T0 + minutes * MIN) / 1000).to_string();
    let dir = install(base, "codex", &CODEX.replace("RESET", &reset));
    std::fs::write(dir.join("used"), used.to_string()).unwrap();
    dir
}

fn runs(dir: &Path, tool: &str) -> usize {
    std::fs::read_to_string(dir.join(format!("{tool}-runs"))).map_or(0, |s| s.lines().count())
}

fn names(rig: &Rig) -> Vec<String> {
    rig.rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting && e.opacity > 0.0)
        .flat_map(|e| [e.label, e.text])
        .flatten()
        .collect()
}

fn says(rig: &Rig, words: &str) -> bool {
    names(rig).iter().any(|n| n.contains(words))
}

fn wait_for(rig: &mut Rig, words: &str) {
    let by = Instant::now() + Duration::from_secs(20);
    while !says(rig, words) {
        assert!(
            Instant::now() < by,
            "never said {words:?}: {:#?}",
            names(rig)
        );
        std::thread::sleep(Duration::from_millis(20));
        rig.sync();
    }
}

fn click(rig: &mut Rig, role: &str, name: &str) {
    rig.rt
        .find_by_role(role, name)
        .unwrap_or_else(|e| panic!("no {role} {name:?}: {e:?}"));
    rig.rt.click_by_role(role, name);
    rig.sync();
}

fn escape(rig: &mut Rig) {
    rig.rt.key(rune::KeyEvent {
        key: rune::Key::Escape,
        mods: rune::Mods::default(),
    });
    rig.sync();
}

#[test]
fn nothing_runs_until_a_tool_is_switched_on_with_its_consent_in_view() {
    let base = temp_dir();
    let tools = install_codex(&base, 62, 60);
    install(&base, "agy", AGY);
    let mut rig = Rig::launch(&base, T0);
    rig.advance(12 * MIN);
    click(&mut rig, "button", "AI limits");
    assert!(says(&rig, "Runs your installed Codex now, on Check now"));
    assert!(says(&rig, "Runs agy --version and agy usage"));
    assert!(says(&rig, "a status line command you add"));
    assert_eq!((runs(&tools, "codex"), runs(&tools, "agy")), (0, 0));
    assert!(!base.join("ai-limits.json").exists());

    click(&mut rig, "switch", "Codex");
    wait_for(&mut rig, "5-hour: 62% used");
    assert_eq!((runs(&tools, "codex"), runs(&tools, "agy")), (1, 0));
    rig.quit();
}

#[test]
fn today_shows_the_pressing_limit_and_drops_the_number_once_it_is_old() {
    let base = temp_dir();
    let tools = install_codex(&base, 62, 60);
    let mut rig = Rig::launch(&base, T0);
    click(&mut rig, "button", "AI limits");
    click(&mut rig, "switch", "Codex");
    wait_for(&mut rig, "5-hour: 62% used");
    assert!(says(&rig, "Weekly: 0% used, reset unknown"));
    escape(&mut rig);
    assert!(says(&rig, "Codex: 5-hour 62% used \u{b7} resets "));

    rig.advance(29 * MIN);
    assert!(says(&rig, "62% used"));
    rig.advance(MIN);
    assert!(says(&rig, "Codex: \u{2014} reading too old"));
    assert!(
        !names(&rig).iter().any(|n| n.contains('%')),
        "no number stays"
    );

    std::fs::write(tools.join("used"), "100").unwrap();
    click(&mut rig, "button", "Check AI limits now");
    wait_for(&mut rig, "Codex: 5-hour exhausted \u{b7} resets ");
    rig.advance(29 * MIN);
    assert!(says(&rig, "5-hour exhausted"));
    rig.advance(MIN);
    assert!(!says(&rig, "exhausted"), "its reset passed");
    rig.quit();
}

#[test]
fn an_idle_window_redraws_when_a_limit_stops_being_true_and_rests_until_then() {
    let base = temp_dir();
    install_codex(&base, 100, 20);
    let mut rig = Rig::launch(&base, T0);
    click(&mut rig, "button", "AI limits");
    click(&mut rig, "switch", "Codex");
    wait_for(&mut rig, "5-hour: Exhausted");
    escape(&mut rig);
    // The 1 Hz tick is all an idle window gets, so its answer decides whether a frame follows.
    let mut tick = |ms: i64| {
        let mut later = rig.rt.state.snapshot().unwrap().clone();
        later.now_ms = T0 + ms;
        rig.rt.update_if(move |s: &mut AppState, tx: &mut Tx| {
            s.published(Published::Snapshot(Box::new(later)), tx)
        })
    };
    assert!(!tick(1_000), "nothing new to draw");
    assert!(!tick(19 * MIN));
    assert!(tick(20 * MIN), "its reset passed");
    assert!(!tick(20 * MIN + 1_000));
    assert!(tick(30 * MIN), "the reading got old");
    rig.quit();
}

#[test]
fn switching_a_tool_off_drops_a_check_still_on_its_way() {
    let base = temp_dir();
    let tools = install(&base, "agy", AGY);
    std::fs::write(tools.join("hold"), "").unwrap();
    let mut rig = Rig::launch(&base, T0);
    click(&mut rig, "button", "AI limits");
    click(&mut rig, "switch", "agy");
    wait_for(&mut rig, "Asking agy");
    while runs(&tools, "agy") == 0 {
        std::thread::sleep(Duration::from_millis(20));
    }
    click(&mut rig, "switch", "agy");
    std::fs::remove_file(tools.join("hold")).unwrap();
    std::thread::sleep(Duration::from_millis(600));
    rig.sync();
    assert!(!says(&rig, "86%"));

    // On again reads anew, and the switch survives a relaunch.
    click(&mut rig, "switch", "agy");
    wait_for(&mut rig, "Gemini Models, 5-hour: 86% left, reset unknown");
    rig.quit();
    let mut rig = Rig::launch(&base, T0 + MIN);
    wait_for(&mut rig, "agy: \u{2014} not checked yet");
    assert_eq!(runs(&tools, "agy"), 2, "a launch never runs agy");
    rig.quit();
}

#[test]
fn coming_back_again_and_again_asks_codex_once_in_ten_minutes() {
    let base = temp_dir();
    let tools = install_codex(&base, 62, 60);
    let mut rig = Rig::launch(&base, T0);
    // The computer's clock runs ahead of the last tick the window saw.
    rig.clock
        .fetch_add(900, std::sync::atomic::Ordering::SeqCst);
    click(&mut rig, "button", "AI limits");
    click(&mut rig, "switch", "Codex");
    wait_for(&mut rig, "5-hour: 62% used");
    let come_back = |ms: i64| {
        rig.rt.state.limits.live().came_back(T0 + ms);
        std::thread::sleep(Duration::from_millis(500));
        runs(&tools, "codex")
    };
    assert_eq!(come_back(0), 1);
    assert_eq!(come_back(9 * MIN), 1);
    assert_eq!(come_back(11 * MIN), 2);
    rig.quit();
}

#[test]
fn returning_to_the_window_asks_only_codex_and_only_while_it_is_on() {
    fn come_back(rig: &mut Rig) {
        rig.rt.window_focus(false);
        rig.sync();
        rig.rt.window_focus(true);
        rig.sync();
    }
    let base = temp_dir();
    let tools = install_codex(&base, 62, 600);
    install(&base, "agy", AGY);
    let mut rig = Rig::launch(&base, T0);
    rig.rt.window_focus(true);
    come_back(&mut rig);
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!((runs(&tools, "codex"), runs(&tools, "agy")), (0, 0));

    click(&mut rig, "button", "AI limits");
    click(&mut rig, "switch", "agy");
    wait_for(&mut rig, "86% left");
    click(&mut rig, "switch", "Codex");
    wait_for(&mut rig, "5-hour: 62% used");
    rig.advance(9 * MIN);
    come_back(&mut rig);
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(runs(&tools, "codex"), 1, "asked less than 10 minutes ago");

    std::fs::write(tools.join("used"), "70").unwrap();
    rig.advance(MIN);
    come_back(&mut rig);
    wait_for(&mut rig, "5-hour: 70% used");
    assert_eq!((runs(&tools, "codex"), runs(&tools, "agy")), (2, 1));
    rig.quit();
}

#[test]
fn every_state_says_when_it_was_read_and_when_it_resets() {
    let limit = |window: &str, amount, resets_in: Option<i64>, ago: i64| Limit {
        group: None,
        window: window.into(),
        amount,
        reached: false,
        resets_at: resets_in.map(|m| T0 + m * MIN),
        as_of: T0 - ago * MIN,
    };
    let used = |p| Ok(Amount::UsedPercent(p));
    let view = |r| tool_view(Tool::Claude, true, false, &r, Some(T0), T0);
    let v = view(Ok(vec![
        limit("5-hour", used(20.0), Some(60), 0),
        limit("Weekly", used(41.0), Some(120), 24 * 60),
    ]));
    assert!(v.lines[0].detail.contains("resets ") && v.lines[0].detail.contains("as of "));
    assert!(v.lines[1].detail.contains("too old now") && v.lines[1].detail.contains("resets "));
    assert_ne!(v.lines[0].detail, v.lines[1].detail);
    assert_eq!(v.as_of, None, "no one time is true of both");

    let same = view(Ok(vec![
        limit("5-hour", used(20.0), Some(60), 0),
        limit(
            "Weekly",
            Err(work_time_quota::Why::NotReported),
            Some(120),
            0,
        ),
    ]));
    assert!(same.as_of.unwrap().starts_with("As of "));
    assert!(
        same.lines[1]
            .detail
            .contains("No amount reported \u{b7} resets ")
    );

    let failed = tool_view(
        Tool::Codex,
        true,
        false,
        &Err(work_time_quota::Why::SignedOut),
        Some(T0),
        T0,
    );
    let told = failed.as_of.unwrap();
    assert!(told.starts_with("Checked ") && told.ends_with("reset unknown"));
}

#[test]
fn a_spend_never_rounds_to_nothing_or_to_its_whole_limit() {
    let words = |used, limit, usd| {
        let l = Limit {
            group: None,
            window: "Spend limit".into(),
            amount: Ok(Amount::Spent { used, limit, usd }),
            reached: false,
            resets_at: None,
            as_of: T0,
        };
        let v = tool_view(Tool::Codex, true, false, &Ok(vec![l]), Some(T0), T0);
        v.lines[0].words.clone()
    };
    assert_eq!(words(0.001, 10.0, false), "0.001 of 10 credits used");
    assert_eq!(words(9.999, 10.0, false), "9.999 of 10 credits used");
    assert_eq!(
        words(10.001, 10.004, false),
        "10.001 of 10.004 credits used"
    );
    assert_eq!(words(1.124, 1.125, false), "1.124 of 1.125 credits used");
    assert_eq!(words(9.999, 10.0, true), "$9.999 of $10 used");
    assert_eq!(words(12.5, 50.0, false), "12.50 of 50 credits used");
    assert_eq!(words(314.12, 500.0, true), "$314.12 of $500 used");
}

#[test]
fn a_missing_tool_says_so_and_never_shows_a_number() {
    let mut rig = Rig::launch(&temp_dir(), T0);
    click(&mut rig, "button", "AI limits");
    click(&mut rig, "switch", "Codex");
    wait_for(&mut rig, "find Codex on this computer");
    escape(&mut rig);
    assert!(says(&rig, "Codex: \u{2014} not found"));
    assert!(!names(&rig).iter().any(|n| n.contains('%')));
    rig.quit();
}

#[test]
fn claude_limits_show_once_claude_code_sends_them() {
    let base = temp_dir();
    let mut rig = Rig::launch(&base, T0);
    click(&mut rig, "button", "AI limits");
    click(&mut rig, "switch", "Claude");
    wait_for(&mut rig, "Nothing from Claude Code yet.");
    assert!(says(&rig, "--claude-statusline"));
    let input = format!(
        r#"{{"rate_limits":{{"seven_day":{{"used_percentage":41.2,"resets_at":{}}}}}}}"#,
        (T0 + 90 * MIN) / 1000
    );
    capture::status_line(input.as_bytes(), &base, T0);
    rig.advance(MIN);
    wait_for(&mut rig, "Weekly: 41% used, resets ");
    assert!(!says(&rig, "--claude-statusline"));

    click(&mut rig, "switch", "Claude");
    assert!(!base.join("claude-limits.json").exists());
    assert!(!says(&rig, "41%"));
    rig.quit();
}

#[test]
fn checking_limits_leaves_the_running_focus_and_the_profile_alone() {
    let base = temp_dir();
    install_codex(&base, 62, 60);
    let mut rig = Rig::launch(&base, T0);
    click(&mut rig, "button", "Start focus without a task");
    rig.advance(5 * MIN);
    escape(&mut rig);
    let export = |rig: &Rig| {
        rig.timer()
            .read_wait(|e, now| e.export(work_time_core::export::ExportFormat::Json, now))
            .unwrap()
            .unwrap()
            .bytes
    };
    let files = |base: &Path| {
        let mut all: Vec<_> = std::fs::read_dir(local(base))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        all.sort();
        all
    };
    let before = rig.rt.state.snapshot().unwrap().clone();
    let (exported, kept) = (export(&rig), files(&base));
    click(&mut rig, "button", "AI limits");
    click(&mut rig, "switch", "Codex");
    wait_for(&mut rig, "5-hour: 62% used");
    let after = rig.rt.state.snapshot().unwrap().clone();
    assert_eq!(
        (after.phase, after.remaining_ms, after.today.pomodoros),
        (before.phase, before.remaining_ms, before.today.pomodoros)
    );
    assert_eq!(export(&rig), exported);
    assert_eq!(files(&base), kept);
    rig.quit();
}
