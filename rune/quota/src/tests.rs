//! What a person may be told about their limits. Expected values come from the product spec
//! (US-301 to US-303) and each tool's own documentation, with synthetic numbers.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use serde_json::json;

use crate::{Amount, Limit, Prefs, Reading, State, Tool, Tools, Why, capture, parse, percent};

/// 2026-12-14 09:00 UTC, in ms and s.
const NOW: i64 = 1_797_238_800_000;
const NOW_S: i64 = NOW / 1000;
const MIN: i64 = 60_000;
const HOUR_S: i64 = 3_600;

fn folder() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "work-time-quota-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// "group/window" and what is said about it at `now`.
fn told(reading: &Reading, now: i64) -> Vec<(String, State)> {
    reading
        .as_ref()
        .unwrap()
        .iter()
        .map(|l| {
            let group = l.group.as_deref().unwrap_or("-");
            (format!("{group}/{}", l.window), l.state(now))
        })
        .collect()
}

fn limit(amount: Result<Amount, Why>) -> Limit {
    Limit {
        group: None,
        window: "5-hour".into(),
        amount,
        reached: false,
        resets_at: Some(NOW + 60 * MIN),
        as_of: NOW,
    }
}

// ---- US-302: the three cases that must never look alike

#[test]
fn a_fresh_zero_used_is_available() {
    let l = limit(Ok(Amount::UsedPercent(0.0)));
    assert_eq!(l.state(NOW), State::Available(Amount::UsedPercent(0.0)));
}

#[test]
fn a_fresh_zero_remaining_is_exhausted_in_every_unit() {
    for spent in [
        Amount::UsedPercent(100.0),
        Amount::LeftPercent(0.0),
        Amount::LeftCount(0.0),
        Amount::Spent {
            used: 50.0,
            limit: 50.0,
            usd: true,
        },
    ] {
        assert_eq!(limit(Ok(spent)).state(NOW), State::Exhausted, "{spent:?}");
    }
}

#[test]
fn an_absent_or_stale_amount_is_unknown_even_when_it_was_zero_or_full() {
    assert_eq!(
        limit(Err(Why::NotReported)).state(NOW),
        State::Unknown(Why::NotReported)
    );
    for used in [0.0, 62.0, 100.0] {
        let l = limit(Ok(Amount::UsedPercent(used)));
        assert_ne!(l.state(NOW + 29 * MIN), State::Unknown(Why::Stale));
        assert_eq!(l.state(NOW + 30 * MIN), State::Unknown(Why::Stale));
        assert_eq!(l.state(NOW - 10 * MIN), State::Unknown(Why::Stale));
    }
}

#[test]
fn an_exhausted_window_is_unknown_not_available_once_its_reset_passes() {
    let mut l = limit(Ok(Amount::UsedPercent(100.0)));
    l.resets_at = Some(NOW + 5 * MIN);
    assert_eq!(l.state(NOW + 4 * MIN), State::Exhausted);
    assert_eq!(l.state(NOW + 5 * MIN), State::Unknown(Why::WindowReset));
}

#[test]
fn small_amounts_never_round_to_nothing_or_everything() {
    let shown: Vec<String> = [0.0, 0.4, 23.5, 41.2, 99.6, 100.0].map(percent).into();
    assert_eq!(shown, ["0%", "<1%", "24%", "41%", ">99%", "100%"]);
}

// ---- Codex: learn.chatgpt.com/docs/app-server, and the schema Codex 0.179 generates

fn codex_result() -> serde_json::Value {
    json!({
        "rateLimits": {"limitId": "codex", "limitName": null,
            "primary": {"usedPercent": 25, "windowDurationMins": 300, "resetsAt": NOW_S + HOUR_S},
            "secondary": null, "rateLimitReachedType": null},
        "rateLimitsByLimitId": {
            "a_other": {"limitId": "a_other", "limitName": "Other model",
                "primary": {"usedPercent": 100, "windowDurationMins": 60, "resetsAt": NOW_S + 60},
                "secondary": null},
            "codex": {"limitId": "codex", "limitName": null,
                "primary": {"usedPercent": 25, "windowDurationMins": 300, "resetsAt": NOW_S + HOUR_S},
                "secondary": {"usedPercent": 0, "windowDurationMins": 10080, "resetsAt": null}}
        },
        "rateLimitResetCredits": {"availableCount": 2, "credits": null},
        "accountId": "acct_synthetic"
    })
}

#[test]
fn codex_windows_keep_their_unit_and_named_limits_stay_separate() {
    let r = parse::codex(codex_result(), NOW);
    assert_eq!(
        told(&r, NOW),
        [
            (
                "-/5-hour".into(),
                State::Available(Amount::UsedPercent(25.0))
            ),
            (
                "-/Weekly".into(),
                State::Available(Amount::UsedPercent(0.0))
            ),
            ("Other model/1-hour".into(), State::Exhausted),
        ]
    );
    let resets: Vec<_> = r.unwrap().iter().map(|l| l.resets_at).collect();
    assert_eq!(resets, [Some(NOW + 60 * MIN), None, Some(NOW + MIN)]);
}

#[test]
fn codex_saying_a_limit_is_reached_wins_over_a_percentage_below_100() {
    let said = [
        json!({"rateLimits": {"primary": {"usedPercent": 40, "windowDurationMins": 300},
            "rateLimitReachedType": "workspace_member_credits_depleted"}}),
        json!({"rateLimits": {"primary": {"usedPercent": 40, "windowDurationMins": 300}},
            "ordinaryUsageAllowed": false}),
    ];
    for answer in said {
        let shown = told(&parse::codex(answer, NOW), NOW);
        assert_eq!(shown[0].1, State::Available(Amount::UsedPercent(40.0)));
        assert_eq!(shown[1], ("-/Included usage".into(), State::Exhausted));
    }
}

#[test]
fn a_codex_spend_limit_is_told_in_its_own_unit() {
    let answer = |used: &str, limit: &str, unit: &str| {
        parse::codex(
            json!({"rateLimits": {"individualLimit": {"used": used, "limit": limit, "unit": unit,
                "remainingPercent": 100, "resetsAt": NOW_S + HOUR_S}}}),
            NOW,
        )
    };
    assert_eq!(
        told(&answer("12.5", "50", "credit"), NOW),
        [(
            "-/Spend limit".into(),
            State::Available(Amount::Spent {
                used: 12.5,
                limit: 50.0,
                usd: false
            })
        )]
    );
    assert_eq!(told(&answer("50", "50", "usd"), NOW)[0].1, State::Exhausted);
    assert_eq!(answer("9", "unlimited", "usd"), Err(Why::NoLimits));
}

#[test]
fn a_codex_answer_without_limits_or_in_another_shape_is_unknown() {
    assert_eq!(
        parse::codex(json!({"rateLimits": {"primary": null}}), NOW),
        Err(Why::NoLimits)
    );
    assert_eq!(parse::codex(json!({}), NOW), Err(Why::Unreadable));
    assert_eq!(
        parse::codex(json!({"rateLimits": {"primary": {"resetsAt": 1}}}), NOW),
        Err(Why::Unreadable)
    );
}

#[test]
fn a_window_already_over_when_read_is_unknown_not_exhausted() {
    for resets in [NOW_S - 1, NOW_S] {
        let codex = json!({"rateLimits": {"primary":
            {"usedPercent": 100, "windowDurationMins": 300, "resetsAt": resets}}});
        let time = chrono::DateTime::from_timestamp(resets, 0)
            .unwrap()
            .to_rfc3339();
        let agy = json!({"command": {"data": {"groups": [{"buckets":
            [{"window": "5h", "remaining_fraction": 0, "reset_time": time}]}]}}});
        for r in [
            parse::codex(codex, NOW),
            parse::agy(agy.to_string().as_bytes(), NOW),
        ] {
            assert_eq!(told(&r, NOW)[0].1, State::Unknown(Why::WindowReset));
        }
    }
}

#[test]
fn a_codex_spend_in_an_unknown_unit_has_no_amount() {
    let spend = |unit: serde_json::Value| {
        let mut limit =
            json!({"used": "1", "limit": "5", "remainingPercent": 80, "resetsAt": NOW_S + HOUR_S});
        if !unit.is_null() {
            limit["unit"] = unit;
        }
        told(
            &parse::codex(json!({"rateLimits": {"individualLimit": limit}}), NOW),
            NOW,
        )[0]
        .1
    };
    let credits = State::Available(Amount::Spent {
        used: 1.0,
        limit: 5.0,
        usd: false,
    });
    assert_eq!(
        spend(json!(null)),
        credits,
        "older servers leave credits out"
    );
    assert_eq!(spend(json!("eur")), State::Unknown(Why::NotReported));
}

// ---- agy: antigravity.google/docs/cli/commands/usage

const AGY: &str = r#"{"status":"SUCCESS","command":{"name":"usage","data":{"groups":[
 {"name":"Gemini Models","buckets":[
  {"id":"gemini-weekly","window":"weekly","remaining_fraction":0.86,"reset_time":"2026-12-17T18:40:27Z"},
  {"id":"gemini-5h","window":"5h","remaining_fraction":0,"reset_time":"2026-12-14T10:00:00.250Z"}]},
 {"name":"Claude and GPT models","buckets":[
  {"id":"3p-5h","window":"5h","disabled":true,"remaining_fraction":1},
  {"id":"3p-weekly","window":"weekly","reset_time":"1970-01-01T00:00:00Z"},
  {"id":"requests","name":"Requests","remaining_amount":14}]}]}}}"#;

#[test]
fn agy_keeps_model_groups_units_and_unreported_amounts_apart() {
    let r = parse::agy(AGY.replace(['\n', '\r'], "").as_bytes(), NOW);
    assert_eq!(
        told(&r, NOW),
        [
            (
                "Gemini Models/Weekly".into(),
                State::Available(Amount::LeftPercent(86.0))
            ),
            ("Gemini Models/5-hour".into(), State::Exhausted),
            (
                "Claude and GPT models/5-hour".into(),
                State::Unknown(Why::NotInUse)
            ),
            (
                "Claude and GPT models/Weekly".into(),
                State::Unknown(Why::NotReported)
            ),
            (
                "Claude and GPT models/Requests".into(),
                State::Available(Amount::LeftCount(14.0))
            ),
        ]
    );
    let resets: Vec<_> = r.unwrap().iter().map(|l| l.resets_at).collect();
    assert_eq!(resets[1], Some(NOW + 60 * MIN));
    assert_eq!(resets[3], None, "a zero date is no scheduled reset");
}

#[test]
fn an_agy_share_outside_0_to_1_is_not_a_number_to_show() {
    for f in ["2", "-0.1", "null"] {
        let json = format!(
            r#"{{"command":{{"data":{{"groups":[{{"buckets":[{{"window":"5h","remaining_fraction":{f}}}]}}]}}}}}}"#
        );
        let r = parse::agy(json.as_bytes(), NOW);
        assert_eq!(told(&r, NOW)[0].1, State::Unknown(Why::NotReported), "{f}");
    }
    assert_eq!(parse::agy(b"Not JSON", NOW), Err(Why::Unreadable));
}

// ---- Claude Code: code.claude.com/docs/en/statusline

fn claude(five: serde_json::Value, week: serde_json::Value, api_ms: i64) -> Vec<u8> {
    json!({
        "session_id": "synthetic-session", "transcript_path": "/synthetic/transcript.jsonl",
        "cwd": "/synthetic/project", "model": {"display_name": "Opus"},
        "cost": {"total_cost_usd": 1.5, "total_api_duration_ms": api_ms},
        "rate_limits": {"five_hour": five, "seven_day": week},
    })
    .to_string()
    .into_bytes()
}

fn used(p: f64, resets_in_s: i64) -> serde_json::Value {
    json!({"used_percentage": p, "resets_at": NOW_S + resets_in_s})
}

fn claude_on() -> PathBuf {
    let dir = folder();
    Prefs::load(&dir).set(Tool::Claude, true).unwrap();
    dir
}

#[test]
fn claude_limits_arrive_from_the_status_line_and_keep_nothing_else() {
    let dir = claude_on();
    assert_eq!(capture::read(&dir), Err(Why::NothingSent));
    let line = capture::status_line(
        &*claude(used(23.5, HOUR_S), used(100.0, 24 * HOUR_S), 10),
        &dir,
        NOW,
    );
    assert_eq!(line, "5-hour 24% used, weekly 100% used");
    assert_eq!(
        told(&capture::read(&dir), NOW),
        [
            (
                "-/5-hour".into(),
                State::Available(Amount::UsedPercent(23.5))
            ),
            ("-/Weekly".into(), State::Exhausted),
        ]
    );
    for entry in std::fs::read_dir(&dir).unwrap() {
        let kept = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        assert!(!kept.contains("synthetic"), "{kept}");
    }
}

#[test]
fn claude_input_without_limits_never_becomes_a_reading_or_erases_one() {
    let dir = claude_on();
    let before_first_answer = br#"{"model":{"display_name":"Opus"}}"#;
    assert_eq!(
        capture::status_line(&before_first_answer[..], &dir, NOW),
        ""
    );
    assert_eq!(capture::read(&dir), Err(Why::NothingSent));
    capture::status_line(&*claude(used(23.5, HOUR_S), json!(null), 10), &dir, NOW);
    capture::status_line(&before_first_answer[..], &dir, NOW + MIN);
    capture::status_line(&b"garbage"[..], &dir, NOW + MIN);
    let r = capture::read(&dir);
    assert_eq!(told(&r, NOW + MIN).len(), 1);
    assert_eq!(r.unwrap()[0].as_of, NOW);
}

#[test]
fn an_idle_claude_session_repeating_itself_does_not_make_old_numbers_fresh() {
    let dir = claude_on();
    let same = claude(used(23.5, 5 * HOUR_S), used(41.2, 24 * HOUR_S), 10);
    capture::status_line(&*same, &dir, NOW);
    capture::status_line(&*same, &dir, NOW + 29 * MIN);
    let r = capture::read(&dir);
    assert_eq!(told(&r, NOW + 31 * MIN)[0].1, State::Unknown(Why::Stale));
    // A new answer with the same numbers does.
    let answered = claude(used(23.5, 5 * HOUR_S), used(41.2, 24 * HOUR_S), 900);
    capture::status_line(&*answered, &dir, NOW + 31 * MIN);
    let r = capture::read(&dir);
    assert_eq!(
        told(&r, NOW + 31 * MIN)[0].1,
        State::Available(Amount::UsedPercent(23.5))
    );
}

#[test]
fn an_older_claude_session_never_lowers_usage_within_a_window() {
    let dir = claude_on();
    let send = |p, resets, api| {
        capture::status_line(&*claude(used(p, resets), json!(null), api), &dir, NOW);
        told(&capture::read(&dir), NOW)[0].1
    };
    assert_eq!(send(100.0, HOUR_S, 10), State::Exhausted);
    assert_eq!(send(60.0, HOUR_S, 5), State::Exhausted);
    assert_eq!(send(5.0, -HOUR_S, 7), State::Exhausted);
    assert_eq!(
        send(2.0, 6 * HOUR_S, 20),
        State::Available(Amount::UsedPercent(2.0)),
        "the next window starts over"
    );
}

#[test]
fn a_claude_gateway_spend_limit_is_told_in_dollars() {
    let dir = claude_on();
    let input = json!({"rate_limits": {"spend_limit": {"used_percentage": 62.8,
        "resets_at": NOW_S + HOUR_S, "used_usd": 314.12, "limit_usd": 500.0, "period": "monthly"}}});
    capture::status_line(input.to_string().as_bytes(), &dir, NOW);
    assert_eq!(
        told(&capture::read(&dir), NOW),
        [(
            "-/Monthly spend".into(),
            State::Available(Amount::Spent {
                used: 314.12,
                limit: 500.0,
                usd: true
            })
        )]
    );
}

/// Input that arrives only after the person did something in Work Time.
struct After<'a, F: FnMut()>(F, &'a [u8]);

impl<F: FnMut()> std::io::Read for After<'_, F> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        (self.0)();
        self.1.read(buf)
    }
}

#[test]
fn claude_input_is_not_even_read_while_claude_is_off() {
    let dir = folder();
    let input = claude(used(23.5, HOUR_S), json!(null), 1);
    let unread = After(|| panic!("read without consent"), &input);
    assert_eq!(capture::status_line(unread, &dir, NOW), "");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
}

#[test]
fn a_status_line_call_from_before_a_switch_keeps_nothing() {
    let input = claude(used(23.5, HOUR_S), json!(null), 1);
    for then_on in [false, true] {
        let dir = claude_on();
        capture::status_line(&*input, &dir, NOW);
        let mut switched = false;
        let late = After(
            || {
                if !std::mem::replace(&mut switched, true) {
                    let mut prefs = Prefs::load(&dir);
                    prefs.set(Tool::Claude, false).unwrap();
                    if then_on {
                        prefs.set(Tool::Claude, true).unwrap();
                    }
                }
            },
            &input,
        );
        assert_eq!(capture::status_line(late, &dir, NOW), "");
        assert_eq!(capture::read(&dir), Err(Why::NothingSent), "{then_on}");
    }
}

#[test]
fn claude_sessions_sending_at_once_lose_nothing() {
    let dir = claude_on();
    std::thread::scope(|s| {
        for p in 1..=16 {
            let dir = &dir;
            s.spawn(move || {
                let (five, week) = (
                    used(f64::from(p), HOUR_S),
                    used(40.0 - f64::from(p), HOUR_S),
                );
                capture::status_line(&*claude(five, week, i64::from(p)), dir, NOW)
            });
        }
    });
    let shown = told(&capture::read(&dir), NOW);
    assert_eq!(shown[0].1, State::Available(Amount::UsedPercent(16.0)));
    assert_eq!(shown[1].1, State::Available(Amount::UsedPercent(39.0)));
}

#[test]
fn a_status_line_call_waits_for_the_one_before_it() {
    let dir = claude_on();
    std::thread::scope(|s| {
        let turn = crate::prefs::turn(&dir).unwrap();
        s.spawn(|| capture::status_line(&*claude(used(23.5, HOUR_S), json!(null), 1), &dir, NOW));
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(capture::read(&dir), Err(Why::NothingSent));
        drop(turn);
    });
    assert_eq!(told(&capture::read(&dir), NOW).len(), 1);
}

#[test]
fn a_status_line_call_that_cant_confirm_consent_prints_nothing() {
    let dir = claude_on();
    let _held = crate::prefs::turn(&dir).unwrap();
    let input = claude(used(23.5, HOUR_S), json!(null), 1);
    assert_eq!(capture::status_line(&*input, &dir, NOW), "");
}

#[test]
fn a_status_line_call_that_finishes_late_never_lowers_newer_usage() {
    let dir = claude_on();
    let (newer, older) = (used(100.0, HOUR_S), used(60.0, HOUR_S));
    capture::status_line(&*claude(newer, json!(null), 20), &dir, NOW + 1_000);
    capture::status_line(&*claude(older, json!(null), 10), &dir, NOW);
    let shown = told(&capture::read(&dir), NOW + 1_000);
    assert_eq!(shown[0].1, State::Exhausted);
}

#[test]
fn a_claude_window_that_is_over_is_neither_kept_nor_printed() {
    let dir = claude_on();
    let input = claude(used(100.0, 0), used(41.2, HOUR_S), 1);
    assert_eq!(capture::status_line(&*input, &dir, NOW), "weekly 41% used");
    assert_eq!(told(&capture::read(&dir), NOW).len(), 1);
}

/// The command inside the setting, as Claude Code reads it.
fn setting(program: &str, windows: bool) -> String {
    let object = format!("{{{}}}", capture::setting(Path::new(program), windows));
    let v: serde_json::Value = serde_json::from_str(&object).unwrap();
    assert_eq!(v["statusLine"]["type"], "command");
    v["statusLine"]["command"].as_str().unwrap().to_string()
}

#[test]
fn the_claude_setting_quotes_the_program_for_its_shell() {
    assert_eq!(
        setting(
            "/Applications/Work Time.app/Contents/MacOS/work-time",
            false
        ),
        "'/Applications/Work Time.app/Contents/MacOS/work-time' --claude-statusline"
    );
    assert_eq!(
        setting(r"C:\Users\Ann O'Neil\Work Time\work-time.exe", true),
        "powershell -NoProfile -Command \"& 'C:/Users/Ann O''Neil/Work Time/work-time.exe' --claude-statusline | Write-Output\""
    );
}

#[test]
fn a_path_a_shell_could_expand_never_reaches_it_as_text() {
    // Encoded with PowerShell's documented form, UTF-16LE in base64.
    assert_eq!(
        setting(r"C:\$A.exe", true),
        "powershell -NoProfile -EncodedCommand JgAgACcAQwA6AFwAJABBAC4AZQB4AGUAJwAgAC0ALQBjAGwAYQB1AGQAZQAtAHMAdABhAHQAdQBzAGwAaQBuAGUAIAB8ACAAVwByAGkAdABlAC0ATwB1AHQAcAB1AHQA"
    );
    for path in [
        r"C:\Budget$USD\a.exe",
        r"C:\`id`\a.exe",
        "C:\\x\u{2019}; calc\\a.exe",
    ] {
        let command = setting(path, true);
        let encoded = command.rsplit(' ').next().unwrap();
        assert!(command.contains("-EncodedCommand"), "{command}");
        assert!(
            encoded
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+/=".contains(c))
        );
    }
}

// ---- consent

#[test]
fn every_tool_is_off_until_switched_on_and_a_broken_file_means_off() {
    let dir = folder();
    let on = |dir: &Path| Tool::ALL.map(|t| Prefs::load(dir).on(t));
    assert_eq!(on(&dir), [false; 3]);
    Prefs::load(&dir).set(Tool::Agy, true).unwrap();
    assert_eq!(on(&dir), [false, false, true]);
    std::fs::write(dir.join("ai-limits.json"), "{\"codex\":").unwrap();
    assert_eq!(on(&dir), [false; 3]);
}

// ---- the real processes, with stand-in tools

/// Puts a stand-in tool in `dir`: a shell script, or a batch file on Windows as npm installs.
fn install(dir: &Path, name: &str, sh: &str, cmd: &str) {
    if cfg!(windows) {
        let body = format!("@echo off\r\n{}\r\n", cmd.replace('\n', "\r\n"));
        std::fs::write(dir.join(format!("{name}.cmd")), body).unwrap();
        return;
    }
    let path = dir.join(name);
    std::fs::write(
        &path,
        format!("#!/bin/sh\ncd \"$(dirname \"$0\")\"\n{sh}\n"),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// Like the real server, it answers only while its input stays open and exits when it closes.
fn install_codex(dir: &Path, answer: &serde_json::Value) {
    std::fs::write(dir.join("answer.json"), format!("{answer}\n")).unwrap();
    install(
        dir,
        "codex",
        r#"[ "$1" = app-server ] || exit 9
read -r hello || exit 1
: > initializing
echo '{"method":"configWarning","params":{}}'
echo '{"id":0,"result":{}}'
read -r ready && read -r ask && [ -n "$ask" ] || exit 0
echo "$ask" > asked
cat answer.json
read -r end; exit 0"#,
        r#"set /p hello=
type nul > initializing
echo {"method":"configWarning","params":{}}
echo {"id":0,"result":{}}
powershell -NoProfile -NonInteractive -Command "$null = [Console]::ReadLine(); $ask = [Console]::ReadLine(); if ($ask) { [IO.File]::WriteAllText('asked', $ask); Get-Content -LiteralPath answer.json; $null = [Console]::ReadLine() }""#,
    );
}

fn tools(dir: &Path) -> Tools {
    let mut dirs = vec![dir.to_path_buf()];
    dirs.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
    // The machine's own tools must never answer for the stand-ins.
    dirs.retain(|d| {
        d == dir
            || !["codex", "agy"].iter().any(|n| {
                d.join(n).exists()
                    || d.join(format!("{n}.exe")).exists()
                    || d.join(format!("{n}.cmd")).exists()
            })
    });
    Tools::within(dirs)
}

#[test]
fn codex_is_asked_through_app_server_and_read_with_the_time_it_answered() {
    let dir = folder();
    install_codex(&dir, &json!({"id": 1, "result": codex_result()}));
    let r = tools(&dir).codex(&dir, || NOW, &|| true);
    assert_eq!(
        told(&r, NOW)[0],
        (
            "-/5-hour".into(),
            State::Available(Amount::UsedPercent(25.0))
        )
    );
    let asked = std::fs::read_to_string(dir.join("asked")).unwrap();
    assert!(asked.contains("account/rateLimits/read"), "{asked}");
}

#[test]
fn a_codex_refusal_is_a_reason_never_its_own_words() {
    let said = |m: &str| json!({"id": 1, "error": {"code": -32600, "message": m}});
    for (m, why) in [
        (
            "codex account authentication required to read rate limits",
            Why::SignedOut,
        ),
        (
            "Invalid request: unknown variant account/rateLimits/read",
            Why::TooOld,
        ),
        ("backend said no to someone@example.com", Why::Unreadable),
    ] {
        let dir = folder();
        install_codex(&dir, &said(m));
        assert_eq!(tools(&dir).codex(&dir, || NOW, &|| true), Err(why), "{m}");
    }
}

fn install_agy(dir: &Path, version: &str, usage: (&str, &str)) {
    install(
        dir,
        "agy",
        &format!(
            "if [ \"$1\" = --version ]; then echo {version}; exit 0; fi\necho \"$@\" >> ran\n{}",
            usage.0
        ),
        &format!(
            "if \"%1\"==\"--version\" (echo {version}& exit /b 0)\necho %* >> \"%~dp0ran\"\n{}",
            usage.1
        ),
    );
}

#[test]
fn agy_is_asked_with_its_usage_command_only() {
    let dir = folder();
    std::fs::write(dir.join("usage.json"), AGY).unwrap();
    install_agy(
        &dir,
        "1.5.22",
        ("cat usage.json", "type \"%~dp0usage.json\""),
    );
    let r = tools(&dir).agy(&dir, || NOW, &|| true);
    assert_eq!(told(&r, NOW)[1].1, State::Exhausted);
    let ran = std::fs::read_to_string(dir.join("ran")).unwrap();
    assert_eq!(ran.trim(), "usage --json");
}

#[test]
fn an_agy_without_the_usage_command_is_never_sent_the_word_as_a_prompt() {
    let dir = folder();
    install_agy(&dir, "1.5.21", ("exit 0", "exit /b 0"));
    assert_eq!(tools(&dir).agy(&dir, || NOW, &|| true), Err(Why::TooOld));
    assert!(!dir.join("ran").exists());
}

#[test]
fn a_signed_out_or_failing_agy_is_a_reason() {
    for (words, why) in [
        (
            "Error: Please sign in to view account usage.",
            Why::SignedOut,
        ),
        ("Error: quota backend unavailable", Why::Unreadable),
    ] {
        let dir = folder();
        install_agy(
            &dir,
            "1.6.2",
            (
                &format!("echo '{words}' >&2; exit 1"),
                &format!("echo {words}>&2\nexit /b 1"),
            ),
        );
        assert_eq!(tools(&dir).agy(&dir, || NOW, &|| true), Err(why));
    }
}

#[test]
fn a_missing_tool_is_not_installed() {
    let dir = folder();
    assert_eq!(
        tools(&dir).codex(&dir, || NOW, &|| true),
        Err(Why::NotInstalled)
    );
    assert_eq!(
        tools(&dir).agy(&dir, || NOW, &|| true),
        Err(Why::NotInstalled)
    );
}

#[test]
fn a_tool_that_hangs_is_ended_with_everything_it_started() {
    let dir = folder();
    // A child of the tool that would leave a mark after the tool was ended.
    install_agy(
        &dir,
        "1.6.2",
        (
            "(sleep 3; echo late > late) &\nsleep 60",
            "ping -n 60 127.0.0.1 >nul",
        ),
    );
    let mut t = tools(&dir);
    t.patience = Duration::from_millis(1_500);
    let from = Instant::now();
    assert_eq!(t.agy(&dir, || NOW, &|| true), Err(Why::TimedOut));
    assert!(from.elapsed() < Duration::from_secs(20));
    if cfg!(unix) {
        std::thread::sleep(Duration::from_secs(4));
        assert!(!dir.join("late").exists());
    }
}

#[test]
fn a_tool_that_exits_leaves_nothing_it_started_behind() {
    let dir = folder();
    std::fs::write(dir.join("usage.json"), AGY).unwrap();
    install_agy(
        &dir,
        "1.6.2",
        (
            "(sleep 3; echo late > late) &\ncat usage.json",
            "start \"\" /b cmd /c \"ping -n 4 127.0.0.1 >nul & echo late> late\"\ntype \"%~dp0usage.json\"",
        ),
    );
    let from = Instant::now();
    assert!(tools(&dir).agy(&dir, || NOW, &|| true).is_ok());
    assert!(
        from.elapsed() < Duration::from_secs(3),
        "waited for the child"
    );
    std::thread::sleep(Duration::from_secs(5));
    assert!(!dir.join("late").exists());
}

#[test]
fn switching_off_ends_a_running_tool_and_sends_it_nothing_more() {
    let dir = folder();
    let wait = |n| {
        (
            format!("sleep {n}"),
            format!("ping -n {} 127.0.0.1 >nul", n + 1),
        )
    };
    let (sh, cmd) = wait(2);
    install(
        &dir,
        "agy",
        &format!("if [ \"$1\" = --version ]; then {sh}; echo 1.6.2; exit 0; fi\necho ran > ran"),
        &format!(
            "if \"%1\"==\"--version\" (\n{cmd}\necho 1.6.2\nexit /b 0\n)\necho ran> \"%~dp0ran\""
        ),
    );
    install(
        &dir,
        "codex",
        &format!(
            "read -r hello; {sh}; echo '{{\"id\":0,\"result\":{{}}}}'\nread -r ready && echo ran > ran"
        ),
        &format!(
            "set /p hello=\n{cmd}\necho {{\"id\":0,\"result\":{{}}}}\nset /p ready=\necho ran> \"%~dp0ran\""
        ),
    );
    let t = tools(&dir);
    type Ask<'a> = &'a dyn Fn(&dyn Fn() -> bool) -> Reading;
    let asks: [Ask; 2] = [&|on| t.agy(&dir, || NOW, on), &|on| {
        t.codex(&dir, || NOW, on)
    }];
    for ask in asks {
        let from = Instant::now();
        let on = || from.elapsed() < Duration::from_millis(700);
        assert_eq!(ask(&on), Err(Why::NotChecked));
        assert!(from.elapsed() < Duration::from_secs(2));
    }
    std::thread::sleep(Duration::from_secs(3));
    assert!(!dir.join("ran").exists());
    let never = t.agy(&dir, || NOW, &|| false);
    assert_eq!(never, Err(Why::NotChecked));
}

#[test]
fn codex_answering_just_after_the_switch_goes_off_is_asked_nothing() {
    let dir = folder();
    install_codex(&dir, &json!({"id": 1, "result": codex_result()}));
    let on = || !dir.join("initializing").exists();
    assert_eq!(tools(&dir).codex(&dir, || NOW, &on), Err(Why::NotChecked));
    assert!(!dir.join("asked").exists());
}

#[test]
fn a_flood_of_output_is_refused() {
    let dir = folder();
    std::fs::write(dir.join("flood"), vec![b'x'; 1_200_000]).unwrap();
    install_agy(&dir, "1.6.2", ("cat flood", "type \"%~dp0flood\""));
    let mut t = tools(&dir);
    t.patience = Duration::from_secs(10);
    assert_eq!(t.agy(&dir, || NOW, &|| true), Err(Why::Unreadable));
}
