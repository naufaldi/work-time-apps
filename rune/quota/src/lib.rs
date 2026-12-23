//! What Codex, Claude Code and agy report about their own limits (US-301 to US-303).
//!
//! Each tool is asked only through the read-only interface its maker documents: `codex
//! app-server` (`account/rateLimits/read`), Claude Code's status line input (`rate_limits`)
//! and `agy usage --json`. Nothing here opens a credential file, keychain or cookie, starts a
//! model turn or keeps a tool's raw output: a reading is numbers, names and times, and a
//! failure is a [`Why`], never the tool's own words.

#![deny(unsafe_code)]

pub mod capture;
mod group;
mod parse;
mod prefs;
mod run;
mod tools;

pub use prefs::Prefs;
pub use tools::Tools;

/// A reading older than this no longer says what is left.
pub const STALE_MS: i64 = 30 * 60_000;
/// How far ahead of the clock a reading may sit before it can't be trusted.
const SKEW_MS: i64 = 2 * 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tool {
    Codex,
    Claude,
    Agy,
}

impl Tool {
    pub const ALL: [Tool; 3] = [Tool::Codex, Tool::Claude, Tool::Agy];

    pub fn name(self) -> &'static str {
        match self {
            Tool::Codex => "Codex",
            Tool::Claude => "Claude",
            Tool::Agy => "agy",
        }
    }
}

/// An amount in the unit the tool reports it in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Amount {
    UsedPercent(f64),
    LeftPercent(f64),
    LeftCount(f64),
    Spent { used: f64, limit: f64, usd: bool },
}

impl Amount {
    fn exhausted(self) -> bool {
        match self {
            Amount::UsedPercent(p) => p >= 100.0,
            Amount::LeftPercent(n) | Amount::LeftCount(n) => n <= 0.0,
            Amount::Spent { used, limit, .. } => used >= limit,
        }
    }

    /// How much is gone, from 0 to 1, where the tool's unit can say.
    pub fn used_share(self) -> Option<f64> {
        match self {
            Amount::UsedPercent(p) => Some(p / 100.0),
            Amount::LeftPercent(p) => Some(1.0 - p / 100.0),
            Amount::LeftCount(_) => None,
            Amount::Spent { used, limit, .. } => (limit > 0.0).then(|| used / limit),
        }
    }
}

/// Why there is no number to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Nothing has been read since Work Time opened.
    NotChecked,
    /// Claude Code hasn't sent its status line input yet.
    NothingSent,
    NotInstalled,
    /// The installed version has no such command.
    TooOld,
    SignedOut,
    TimedOut,
    /// The tool failed or answered in a form this build doesn't know.
    Unreadable,
    /// The tool answered and named no limit.
    NoLimits,
    /// The tool named the limit without an amount.
    NotReported,
    /// The tool says this limit doesn't apply right now.
    NotInUse,
    Stale,
    /// The window reset after this was read.
    WindowReset,
}

/// One limit as the tool reported it.
#[derive(Clone, Debug, PartialEq)]
pub struct Limit {
    /// The model group or named allowance, when the tool names one.
    pub group: Option<String>,
    /// "5-hour", "Weekly".
    pub window: String,
    pub amount: Result<Amount, Why>,
    /// The tool says this limit is reached, whatever the amount.
    pub reached: bool,
    pub resets_at: Option<i64>,
    /// When the amount was read, in epoch ms.
    pub as_of: i64,
}

pub type Reading = Result<Vec<Limit>, Why>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Available(Amount),
    Exhausted,
    Unknown(Why),
}

impl Limit {
    /// What can be said about this limit at `now`. Only a current amount is a number; the rest
    /// is unknown with its reason.
    pub fn state(&self, now: i64) -> State {
        if self.resets_at.is_some_and(|at| at <= now) {
            return State::Unknown(Why::WindowReset);
        }
        if now - self.as_of >= STALE_MS || self.as_of - now > SKEW_MS {
            return State::Unknown(Why::Stale);
        }
        if self.reached {
            return State::Exhausted;
        }
        match self.amount {
            Err(why) => State::Unknown(why),
            Ok(a) if a.exhausted() => State::Exhausted,
            Ok(a) => State::Available(a),
        }
    }
}

/// A whole percentage that never rounds a little into nothing or nearly all into all.
pub fn percent(p: f64) -> String {
    if p > 0.0 && p < 1.0 {
        "<1%".into()
    } else if p > 99.0 && p < 100.0 {
        ">99%".into()
    } else {
        format!("{p:.0}%")
    }
}

#[cfg(test)]
mod tests;
