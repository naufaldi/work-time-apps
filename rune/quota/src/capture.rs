//! Claude Code only hands its limits to the status line command, so Work Time offers one
//! (`work-time --claude-statusline`). It keeps the percentages, reset times and when they
//! arrived in `<data>/claude-limits.json`, and nothing else from the input.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::parse::{ClaudeInput, ClaudeLimits, ClaudeWindow};
use crate::{Amount, Limit, Prefs, Reading, STALE_MS, Tool, Why, percent};

const FILE: &str = "claude-limits.json";
/// The most input the command reads.
pub const INPUT_MAX: u64 = 1024 * 1024;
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
    let Some((sent, used)) = sent.and_then(|w| Some((w, w.percent()?))) else {
        return kept;
    };
    if sent
        .resets_at
        .is_some_and(|at| at.saturating_mul(1000) <= now)
    {
        return kept;
    }
    if let Some(k) = &kept {
        if k.used_percentage == used && k.resets_at == sent.resets_at && k.api_ms == api_ms {
            return kept;
        }
        let fresh = (0..STALE_MS).contains(&(now - k.seen_ms));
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

/// Handles one status line call: keeps the limits when Claude is switched on in Work Time and
/// returns the line Claude Code shows.
pub fn status_line(input: &[u8], dir: &Path, now: i64) -> String {
    let Ok(input) = serde_json::from_slice::<ClaudeInput>(input) else {
        return String::new();
    };
    let Some(limits) = input.rate_limits else {
        return String::new();
    };
    if Prefs::load(dir).on(Tool::Claude) {
        let api_ms = input.cost.and_then(|c| c.total_api_duration_ms);
        keep(&limits, api_ms, dir, now);
    }
    [
        ("5-hour", limits.five_hour),
        ("weekly", limits.seven_day),
        ("spend", limits.spend_limit),
    ]
    .into_iter()
    .filter_map(|(label, w)| Some(format!("{label} {} used", percent(w?.percent()?))))
    .collect::<Vec<_>>()
    .join(" · ")
}

fn keep(limits: &ClaudeLimits, api_ms: Option<f64>, dir: &Path, now: i64) {
    let was = load(dir).unwrap_or_default();
    let next = Kept {
        five_hour: merge(was.five_hour, limits.five_hour.as_ref(), api_ms, now),
        seven_day: merge(was.seven_day, limits.seven_day.as_ref(), api_ms, now),
        spend_limit: merge(was.spend_limit, limits.spend_limit.as_ref(), api_ms, now),
    };
    let Ok(bytes) = serde_json::to_vec(&next) else {
        return;
    };
    let draft = dir.join(format!("{FILE}.{}", std::process::id()));
    if std::fs::write(&draft, bytes)
        .and_then(|()| std::fs::rename(&draft, path(dir)))
        .is_err()
    {
        let _ = std::fs::remove_file(&draft);
    }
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

/// Forgets what Claude Code sent.
pub fn forget(dir: &Path) {
    let _ = std::fs::remove_file(path(dir));
}
