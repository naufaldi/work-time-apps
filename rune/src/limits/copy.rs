//! Words for AI limits. An amount appears only while it is current; everything else is a dash
//! with its reason.

use chrono::{DateTime, Local, LocalResult, TimeZone};
use work_time_quota::{Amount, Limit, Reading, State, Tool, Why, percent};

pub const TITLE: &str = "AI limits";
pub const DESCRIPTION: &str = "What each tool says is left. Never counts as focus.";
pub const NOT_SAVED: &str = "Couldn\u{2019}t save that switch, so nothing changed. Try again.";
pub const CLAUDE_SETUP: &str = "Claude Code shares its limits only with its status line. Add this inside the braces of ~/.claude/settings.json, then send Claude a message.";
pub const CLAUDE_HAS_ONE: &str =
    "Already have a status line? Keep it, and have its script pass its input to this command too.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Exhausted,
    Unknown,
}

/// One limit in the panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub group: Option<String>,
    pub window: String,
    pub words: String,
    /// "resets 14:00", after why there is no amount.
    pub detail: String,
    pub tone: Tone,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolView {
    pub tool: Tool,
    pub on: bool,
    pub checking: bool,
    /// Today's one line for the tool: the limit closest to running out.
    pub chip: String,
    pub tone: Tone,
    pub lines: Vec<Line>,
    /// Why there are no lines.
    pub reason: Option<String>,
    /// When every line was read, or what a tool without lines can still say about time.
    pub as_of: Option<String>,
    /// Claude Code still needs its setting.
    pub needs_setup: bool,
}

/// What switching a tool on makes Work Time do.
pub fn consent(tool: Tool) -> &'static str {
    match tool {
        Tool::Codex => {
            "Runs your installed Codex now, on Check now, and when you open or return here, 10 minutes apart. Sends no prompt."
        }
        Tool::Claude => {
            "Keeps, on this computer, the limits and answer times Claude Code sends to a status line command you add."
        }
        Tool::Agy => "Runs agy --version and agy usage now and on Check now. Sends no prompt.",
    }
}

fn local(ms: i64) -> Option<DateTime<Local>> {
    match Local.timestamp_millis_opt(ms) {
        LocalResult::Single(t) | LocalResult::Ambiguous(t, _) => Some(t),
        LocalResult::None => None,
    }
}

/// "14:00" today, "Mon 14:00" within the week, "30 Dec 14:00" beyond it.
fn when(ms: i64, now: i64) -> String {
    let (Some(at), Some(today)) = (local(ms), local(now)) else {
        return "\u{2014}".into();
    };
    let days = (at.date_naive() - today.date_naive()).num_days();
    let form = match days {
        0 => "%H:%M",
        -6..=6 => "%a %H:%M",
        _ => "%-d %b %H:%M",
    };
    at.format(form).to_string()
}

fn number(n: f64) -> String {
    if n.fract() == 0.0 {
        format!("{n:.0}")
    } else {
        cents(n)
    }
}

/// Two decimals, or all of them where two would say nothing.
fn cents(n: f64) -> String {
    if n > 0.0 && n < 0.01 {
        n.to_string()
    } else {
        format!("{n:.2}")
    }
}

/// What is used and its limit, both in full where two decimals would make it look all gone.
fn spent(used: f64, limit: f64, short: fn(f64) -> String) -> (String, String) {
    if used < limit && (used * 100.0).round() >= (limit * 100.0).round() {
        (used.to_string(), limit.to_string())
    } else {
        (short(used), number(limit))
    }
}

fn amount(a: Amount) -> String {
    match a {
        Amount::UsedPercent(p) => format!("{} used", percent(p)),
        Amount::LeftPercent(p) => format!("{} left", percent(p)),
        Amount::LeftCount(n) => format!("{} left", number(n)),
        Amount::Spent {
            used,
            limit,
            usd: true,
        } => {
            let (used, limit) = spent(used, limit, cents);
            format!("${used} of ${limit} used")
        }
        Amount::Spent { used, limit, .. } => {
            let (used, limit) = spent(used, limit, number);
            format!("{used} of {limit} credits used")
        }
    }
}

/// Why a whole tool has nothing to show.
fn tool_reason(tool: Tool, why: Why) -> String {
    let name = tool.name();
    match (why, tool) {
        (Why::NotChecked, _) => "Not checked since Work Time opened.".into(),
        (Why::NothingSent, _) => "Nothing from Claude Code yet.".into(),
        (Why::NotInstalled, _) => format!("Work Time can\u{2019}t find {name} on this computer."),
        (Why::TooOld, Tool::Agy) => "Update agy to 1.5.22 or later, then check again.".into(),
        (Why::TooOld, _) => format!("Update {name}, then check again."),
        (Why::SignedOut, Tool::Codex) => {
            "Sign in to Codex with your ChatGPT account, then check again.".into()
        }
        (Why::SignedOut, Tool::Agy) => {
            "Sign in to agy with your Google account, then check again.".into()
        }
        (Why::TimedOut, _) => format!("{name} didn\u{2019}t answer in time. Check again."),
        (Why::NoLimits, _) => format!("{name} reported no limits for this account."),
        _ => format!("Couldn\u{2019}t read what {name} answered. Check again."),
    }
}

/// The same in a few words, for Today.
fn short_reason(why: Why) -> &'static str {
    match why {
        Why::NotChecked => "not checked yet",
        Why::NothingSent => "waiting for Claude Code",
        Why::NotInstalled => "not found",
        Why::TooOld => "needs an update",
        Why::SignedOut => "signed out",
        Why::TimedOut => "no answer",
        Why::Unreadable => "couldn\u{2019}t read",
        Why::NoLimits => "no limits reported",
        Why::NotReported => "no amount reported",
        Why::NotInUse => "not in use",
        Why::Stale => "reading too old",
        Why::WindowReset => "window has reset",
    }
}

fn line(tool: Tool, l: &Limit, now: i64) -> Line {
    let resets = match l.resets_at {
        Some(at) => format!("resets {}", when(at, now)),
        None => "reset unknown".into(),
    };
    let next = match tool {
        Tool::Claude => "Updates with Claude\u{2019}s next answer.",
        _ => "Check again.",
    };
    let (words, detail, tone) = match l.state(now) {
        State::Available(a) => (amount(a), resets, Tone::Plain),
        State::Exhausted => ("Exhausted".into(), resets, Tone::Exhausted),
        State::Unknown(why) => {
            let detail = match why {
                Why::Stale => format!(
                    "Read {}, too old now \u{b7} {resets}. {next}",
                    when(l.as_of, now)
                ),
                Why::WindowReset => format!(
                    "Its reset time, {}, has passed. {next}",
                    when(l.resets_at.unwrap_or(now), now)
                ),
                Why::NotInUse => {
                    format!(
                        "{} says it isn\u{2019}t in use \u{b7} {resets}",
                        tool.name()
                    )
                }
                _ => format!("No amount reported \u{b7} {resets}"),
            };
            ("\u{2014}".into(), detail, Tone::Unknown)
        }
    };
    Line {
        group: l.group.clone(),
        window: l.window.clone(),
        words,
        detail,
        tone,
    }
}

/// Which limit speaks for the tool on Today: an exhausted one, else the most used, else one
/// counted without a share, else an unknown one.
fn pressing(limits: &[Limit], now: i64) -> Option<&Limit> {
    let rank = |l: &Limit| match l.state(now) {
        State::Exhausted => 3.0,
        State::Available(a) => 1.0 + a.used_share().unwrap_or(0.0).clamp(0.0, 1.0),
        State::Unknown(_) => 0.0,
    };
    limits
        .iter()
        .reduce(|best, l| if rank(l) > rank(best) { l } else { best })
}

/// `checked_at` is when the tool was last asked.
pub fn tool_view(
    tool: Tool,
    on: bool,
    checking: bool,
    reading: &Reading,
    checked_at: Option<i64>,
    now: i64,
) -> ToolView {
    let mut v = ToolView {
        tool,
        on,
        checking: checking && tool != Tool::Claude,
        chip: String::new(),
        tone: Tone::Unknown,
        lines: Vec::new(),
        reason: None,
        as_of: None,
        needs_setup: false,
    };
    if !on {
        return v;
    }
    match reading {
        Err(_) if v.checking => {
            v.chip = "checking\u{2026}".into();
            v.reason = Some(format!("Asking {}\u{2026}", tool.name()));
        }
        Err(why) => {
            v.chip = format!("\u{2014} {}", short_reason(*why));
            v.reason = Some(tool_reason(tool, *why));
            v.needs_setup = tool == Tool::Claude && *why == Why::NothingSent;
            // Looking at Claude's file isn't asking Claude.
            v.as_of = Some(match checked_at.filter(|_| tool != Tool::Claude) {
                Some(at) => format!("Checked {} \u{b7} reset unknown", when(at, now)),
                None => "Reset unknown".into(),
            });
        }
        Ok(limits) => {
            v.lines = limits.iter().map(|l| line(tool, l, now)).collect();
            // Claude's windows can arrive at different times; then each says its own.
            let read = |l: &Limit| when(l.as_of, now);
            match limits.split_first() {
                Some((one, rest)) if rest.iter().all(|l| read(l) == read(one)) => {
                    v.as_of = Some(format!("As of {}", read(one)));
                }
                _ => {
                    for (line, l) in v.lines.iter_mut().zip(limits) {
                        if l.state(now) != State::Unknown(Why::Stale) {
                            line.detail = format!("{} \u{b7} as of {}", line.detail, read(l));
                        }
                    }
                }
            }
            if let Some(l) = pressing(limits, now) {
                let told = line(tool, l, now);
                v.tone = told.tone;
                v.chip = match l.state(now) {
                    State::Unknown(why) => format!("\u{2014} {}", short_reason(why)),
                    _ => {
                        let whose = l.group.as_deref().map(|g| format!("{g} "));
                        format!(
                            "{}{} {} \u{b7} {}",
                            whose.unwrap_or_default(),
                            told.window,
                            if told.tone == Tone::Exhausted {
                                "exhausted"
                            } else {
                                &told.words
                            },
                            told.detail
                        )
                    }
                };
            }
        }
    }
    v
}
