//! The three tools' documented answers, turned into [`Limit`]s. Anything missing or malformed
//! becomes a [`Why`], never a zero.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

use crate::{Amount, Limit, Reading, Why};

const NAME_MAX: usize = 48;

/// A name from a tool, safe to draw on one line.
fn name(raw: &str) -> Option<String> {
    let one_line: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let words = one_line.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut cut: String = words.chars().take(NAME_MAX).collect();
    if words.chars().count() > NAME_MAX {
        cut.push('…');
    }
    (!cut.is_empty()).then_some(cut)
}

/// The reset time in epoch ms. A zero date means the tool has none to give. One already past
/// when read is kept: it says the amount belongs to a window that is over.
fn reset_ms(seconds: Option<i64>) -> Option<i64> {
    seconds?.checked_mul(1000).filter(|&ms| ms > 0)
}

fn at_least_zero(n: f64) -> Option<f64> {
    (n.is_finite() && n >= 0.0).then_some(n)
}

fn length(minutes: i64) -> String {
    match minutes {
        10_080 => "Weekly".into(),
        1_440 => "Daily".into(),
        m if m % 1_440 == 0 => format!("{}-day", m / 1_440),
        m if m % 60 == 0 => format!("{}-hour", m / 60),
        m => format!("{m}-minute"),
    }
}

// ---- Codex: the result of `account/rateLimits/read`

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CodexAnswer {
    rate_limits: CodexLimits,
    rate_limits_by_limit_id: Option<BTreeMap<String, CodexLimits>>,
    ordinary_usage_allowed: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CodexLimits {
    limit_id: Option<String>,
    limit_name: Option<String>,
    primary: Option<CodexWindow>,
    secondary: Option<CodexWindow>,
    rate_limit_reached_type: Option<String>,
    individual_limit: Option<CodexSpend>,
    spend_control_reached: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CodexWindow {
    used_percent: f64,
    window_duration_mins: Option<i64>,
    resets_at: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CodexSpend {
    limit: String,
    used: String,
    resets_at: Option<i64>,
    #[serde(default)]
    unit: Option<String>,
}

pub fn codex(result: Value, as_of: i64) -> Reading {
    let answer: CodexAnswer = serde_json::from_value(result).map_err(|_| Why::Unreadable)?;
    let mut all: Vec<(String, CodexLimits)> = match answer.rate_limits_by_limit_id {
        Some(by_id) if !by_id.is_empty() => by_id.into_iter().collect(),
        _ => {
            let id = answer.rate_limits.limit_id.clone();
            vec![(id.unwrap_or_else(|| "codex".into()), answer.rate_limits)]
        }
    };
    all.sort_by_key(|(id, _)| id != "codex");
    let mut out = Vec::new();
    for (id, limits) in all {
        codex_limits(&id, limits, as_of, &mut out);
    }
    if answer.ordinary_usage_allowed == Some(false) && !out.iter().any(is_reached) {
        out.push(reached(None, "Included usage", as_of));
    }
    if out.is_empty() {
        return Err(Why::NoLimits);
    }
    Ok(out)
}

fn is_reached(l: &Limit) -> bool {
    l.reached || l.amount.is_ok_and(|a| a.exhausted())
}

fn reached(group: Option<String>, window: &str, as_of: i64) -> Limit {
    Limit {
        group,
        window: window.into(),
        amount: Err(Why::NotReported),
        reached: true,
        resets_at: None,
        as_of,
    }
}

fn codex_limits(id: &str, limits: CodexLimits, as_of: i64, out: &mut Vec<Limit>) {
    let group = match limits.limit_name.as_deref().and_then(name) {
        Some(n) => Some(n),
        None if id == "codex" => None,
        None => name(id),
    };
    let from = out.len();
    for w in [limits.primary, limits.secondary].into_iter().flatten() {
        out.push(Limit {
            group: group.clone(),
            window: w
                .window_duration_mins
                .filter(|&m| m > 0)
                .map_or_else(|| "Current window".into(), length),
            amount: at_least_zero(w.used_percent)
                .map(Amount::UsedPercent)
                .ok_or(Why::NotReported),
            reached: false,
            resets_at: reset_ms(w.resets_at),
            as_of,
        });
    }
    if let Some(spend) = limits.individual_limit
        && spend.limit != "unlimited"
    {
        let number = |s: &str| s.parse().ok().and_then(at_least_zero);
        let usd = match spend.unit.as_deref() {
            None | Some("credit") => Some(false),
            Some("usd") => Some(true),
            Some(_) => None,
        };
        let amount = match (number(&spend.used), number(&spend.limit), usd) {
            (Some(used), Some(limit), Some(usd)) => Ok(Amount::Spent { used, limit, usd }),
            _ => Err(Why::NotReported),
        };
        out.push(Limit {
            group: group.clone(),
            window: "Spend limit".into(),
            amount,
            reached: limits.spend_control_reached == Some(true),
            resets_at: reset_ms(spend.resets_at),
            as_of,
        });
    }
    if limits.rate_limit_reached_type.is_some() && !out[from..].iter().any(is_reached) {
        out.push(reached(group, "Included usage", as_of));
    }
}

// ---- Claude Code: `rate_limits` in the status line input

#[derive(Deserialize)]
pub struct ClaudeInput {
    pub rate_limits: Option<ClaudeLimits>,
    pub cost: Option<ClaudeCost>,
}

/// Time spent waiting for API answers; it moves only when a new answer arrived.
#[derive(Deserialize)]
pub struct ClaudeCost {
    pub total_api_duration_ms: Option<f64>,
}

#[derive(Deserialize)]
pub struct ClaudeLimits {
    pub five_hour: Option<ClaudeWindow>,
    pub seven_day: Option<ClaudeWindow>,
    pub spend_limit: Option<ClaudeWindow>,
}

#[derive(Deserialize)]
pub struct ClaudeWindow {
    pub used_percentage: Option<f64>,
    pub resets_at: Option<i64>,
    pub used_usd: Option<f64>,
    pub limit_usd: Option<f64>,
    pub period: Option<String>,
}

impl ClaudeWindow {
    /// What is used at `now`. A window whose reset has passed says nothing any more.
    pub fn percent(&self, now: i64) -> Option<f64> {
        let over = reset_ms(self.resets_at).is_some_and(|at| at <= now);
        self.used_percentage
            .filter(|_| !over)
            .and_then(at_least_zero)
    }
    pub fn dollars(&self) -> Option<(f64, f64)> {
        Some((
            at_least_zero(self.used_usd?)?,
            at_least_zero(self.limit_usd?)?,
        ))
    }
}

// ---- agy: `agy usage --json`

#[derive(Deserialize)]
struct AgyAnswer {
    command: AgyCommand,
}

#[derive(Deserialize)]
struct AgyCommand {
    data: AgyData,
}

#[derive(Deserialize)]
struct AgyData {
    #[serde(default)]
    groups: Vec<AgyGroup>,
}

#[derive(Deserialize)]
struct AgyGroup {
    name: Option<String>,
    #[serde(default)]
    buckets: Vec<AgyBucket>,
}

#[derive(Deserialize)]
struct AgyBucket {
    id: Option<String>,
    name: Option<String>,
    window: Option<String>,
    remaining_fraction: Option<f64>,
    remaining_amount: Option<f64>,
    reset_time: Option<String>,
    #[serde(default)]
    disabled: bool,
}

pub fn agy(json: &[u8], as_of: i64) -> Reading {
    let answer: AgyAnswer = serde_json::from_slice(json).map_err(|_| Why::Unreadable)?;
    let mut out = Vec::new();
    for g in answer.command.data.groups {
        let group = g.name.as_deref().and_then(name);
        for b in g.buckets {
            let amount = if b.disabled {
                Err(Why::NotInUse)
            } else {
                let share = b.remaining_fraction.filter(|f| (0.0..=1.0).contains(f));
                let count = b.remaining_amount.and_then(at_least_zero);
                share
                    .map(|f| Amount::LeftPercent(f * 100.0))
                    .or(count.map(Amount::LeftCount))
                    .ok_or(Why::NotReported)
            };
            let window = match b.window.as_deref() {
                Some("5h") => Some("5-hour".into()),
                Some("weekly") => Some("Weekly".into()),
                other => other
                    .and_then(name)
                    .or_else(|| b.name.as_deref().and_then(name))
                    .or_else(|| b.id.as_deref().and_then(name)),
            };
            let resets = b
                .reset_time
                .and_then(|t| chrono::DateTime::parse_from_rfc3339(&t).ok())
                .map(|t| t.timestamp());
            out.push(Limit {
                group: group.clone(),
                window: window.unwrap_or_else(|| "Current window".into()),
                amount,
                reached: false,
                resets_at: reset_ms(resets),
                as_of,
            });
        }
    }
    if out.is_empty() {
        return Err(Why::NoLimits);
    }
    Ok(out)
}
