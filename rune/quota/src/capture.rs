//! Claude Code only hands its limits to the status line command, so Work Time offers one
//! (`work-time --claude-statusline`). It keeps the percentages, reset times and when they
//! arrived in `<data>/claude-limits.json`, and nothing else from the input. While Claude is off
//! it reads and prints nothing.

use std::io::{self, Read};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::parse::{ClaudeInput, ClaudeLimits, ClaudeWindow};
use crate::prefs::{replace, turn};
use crate::{Amount, Limit, Prefs, Reading, SKEW_MS, STALE_MS, Why, percent};

const FILE: &str = "claude-limits.json";
/// The most input the command reads.
const INPUT_MAX: u64 = 1024 * 1024;
/// Reset times this close (seconds) belong to one window.
const SAME_WINDOW_S: i64 = 60;

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    five_hour: Option<Window>,
    seven_day: Option<Window>,
    spend_limit: Option<Window>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Window {
    used_percentage: f64,
    /// Epoch seconds, as Claude Code sends it.
    resets_at: Option<i64>,
    dollars: Option<(f64, f64)>,
    period: Option<String>,
    api_ms: Option<f64>,
    seen_ms: i64,
}

fn path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

fn load(dir: &Path) -> Option<Kept> {
    serde_json::from_slice(&std::fs::read(path(dir)).ok()?).ok()
}

/// Every open Claude Code session sends its own last known numbers, some of them old. Within
/// one window usage only grows, so a lower number, an earlier window or a repeat without a new
/// API answer never replaces or refreshes what is kept.
fn merge(
    kept: Option<Window>,
    sent: Option<&ClaudeWindow>,
    api_ms: Option<f64>,
    now: i64,
) -> Option<Window> {
    let Some((sent, used)) = sent.and_then(|w| Some((w, w.percent(now)?))) else {
        return kept;
    };
    if let Some(k) = &kept {
        if k.used_percentage == used && k.resets_at == sent.resets_at && k.api_ms == api_ms {
            return kept;
        }
        // A call that started earlier can finish later, so what is kept may be a little newer.
        let fresh = (-SKEW_MS..STALE_MS).contains(&(now - k.seen_ms));
        if fresh && let (Some(a), Some(b)) = (sent.resets_at, k.resets_at) {
            let apart = a.saturating_sub(b);
            if apart < -SAME_WINDOW_S || (apart <= SAME_WINDOW_S && used < k.used_percentage) {
                return kept;
            }
        }
    }
    Some(Window {
        used_percentage: used,
        resets_at: sent.resets_at,
        dollars: sent.dollars(),
        period: sent
            .period
            .clone()
            .filter(|p| matches!(p.as_str(), "daily" | "weekly" | "monthly")),
        api_ms,
        seen_ms: now,
    })
}

/// Handles one status line call: reads the input, keeps its limits and returns the line Claude
/// Code shows. Does none of it unless Claude is switched on in Work Time.
pub fn status_line(input: impl Read, dir: &Path, now: i64) -> String {
    let Some(consent) = Prefs::load(dir).claude_turn() else {
        return String::new();
    };
    let mut bytes = Vec::new();
    if input.take(INPUT_MAX).read_to_end(&mut bytes).is_err() {
        return String::new();
    }
    let Ok(input) = serde_json::from_slice::<ClaudeInput>(&bytes) else {
        return String::new();
    };
    let Some(limits) = input.rate_limits else {
        return String::new();
    };
    let api_ms = input.cost.and_then(|c| c.total_api_duration_ms);
    if !keep(&limits, api_ms, dir, now, consent).unwrap_or(false) {
        return String::new();
    }
    [
        ("5-hour", limits.five_hour),
        ("weekly", limits.seven_day),
        ("spend", limits.spend_limit),
    ]
    .into_iter()
    .filter_map(|(label, w)| Some(format!("{label} {} used", percent(w?.percent(now)?))))
    .collect::<Vec<_>>()
    .join(", ")
}

/// Merges the limits into what is kept. False when Claude was switched since `consent`; an error
/// leaves that unknown or the limits unsaved.
fn keep(
    limits: &ClaudeLimits,
    api_ms: Option<f64>,
    dir: &Path,
    now: i64,
    consent: u64,
) -> io::Result<bool> {
    let _turn = turn(dir)?;
    if Prefs::load(dir).claude_turn() != Some(consent) {
        return Ok(false);
    }
    let was = load(dir).unwrap_or_default();
    let next = Kept {
        five_hour: merge(was.five_hour, limits.five_hour.as_ref(), api_ms, now),
        seven_day: merge(was.seven_day, limits.seven_day.as_ref(), api_ms, now),
        spend_limit: merge(was.spend_limit, limits.spend_limit.as_ref(), api_ms, now),
    };
    replace(dir, FILE, &serde_json::to_vec(&next)?)?;
    Ok(true)
}

/// What Claude Code last sent.
pub fn read(dir: &Path) -> Reading {
    if !path(dir).exists() {
        return Err(Why::NothingSent);
    }
    let kept = load(dir).ok_or(Why::Unreadable)?;
    let limit = |window: String, w: Window| Limit {
        group: None,
        window,
        amount: Ok(match w.dollars {
            Some((used, limit)) if w.used_percentage < 100.0 && used < limit => Amount::Spent {
                used,
                limit,
                usd: true,
            },
            _ => Amount::UsedPercent(w.used_percentage),
        }),
        reached: false,
        resets_at: w.resets_at.and_then(|s| s.checked_mul(1000)),
        as_of: w.seen_ms,
    };
    let spend = |w: &Window| match w.period.as_deref() {
        Some("daily") => "Daily spend".to_string(),
        Some("weekly") => "Weekly spend".into(),
        Some("monthly") => "Monthly spend".into(),
        _ => "Spend limit".into(),
    };
    let mut out = Vec::new();
    out.extend(kept.five_hour.map(|w| limit("5-hour".into(), w)));
    out.extend(kept.seven_day.map(|w| limit("Weekly".into(), w)));
    out.extend(kept.spend_limit.map(|w| limit(spend(&w), w)));
    if out.is_empty() {
        return Err(Why::NothingSent);
    }
    Ok(out)
}

/// Deletes what Claude Code sent. Needs the [`turn`].
pub(crate) fn forget(dir: &Path) -> io::Result<()> {
    match std::fs::remove_file(path(dir)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// The setting that makes Claude Code send its limits to `program`. On Windows, Claude Code may
/// run it through Git Bash or PowerShell, and this form means the same in both.
pub fn setting(program: &Path, windows: bool) -> String {
    let path = program.to_string_lossy();
    let command = if windows {
        // PowerShell also ends a quoted string at a curly quote. The pipe makes it wait for
        // Work Time, which has no console.
        let quoted: String = path
            .chars()
            .flat_map(|c| {
                let quote = matches!(c, '\'' | '\u{2018}'..='\u{201b}');
                std::iter::repeat_n(c, if quote { 2 } else { 1 })
            })
            .collect();
        let plain = |c: char| c.is_alphanumeric() || " \\:/._-~()'".contains(c);
        if path.chars().all(plain) {
            let script = quoted.replace('\\', "/");
            format!(
                "powershell -NoProfile -Command \"& '{script}' --claude-statusline | Write-Output\""
            )
        } else {
            // Anything a shell could expand stays out of its sight.
            let script = format!("& '{quoted}' --claude-statusline | Write-Output");
            let utf16: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
            format!("powershell -NoProfile -EncodedCommand {}", base64(&utf16))
        }
    } else {
        format!("'{}' --claude-statusline", path.replace('\'', "'\\''"))
    };
    let value = serde_json::json!({"type": "command", "command": command});
    format!("\"statusLine\": {value}")
}

fn base64(bytes: &[u8]) -> String {
    const SET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    bytes
        .chunks(3)
        .flat_map(|c| {
            let n = c.iter().fold(0, |n, &b| n << 8 | u32::from(b)) << (8 * (3 - c.len()));
            (0..4).map(move |i| match i <= c.len() {
                true => SET[(n >> (18 - 6 * i) & 63) as usize] as char,
                false => '=',
            })
        })
        .collect()
}
