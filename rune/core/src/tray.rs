use chrono::{Local, LocalResult, TimeZone};

use crate::model::Snapshot;

/// What the tray/menubar shows for one snapshot: a static title and tooltip, plus the two
/// menu items. Kept pure so the focus-done text and menu labels can be tested without a tray.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayView {
    pub title: String,
    pub tooltip: String,
    pub primary: (&'static str, bool),
    pub secondary: (&'static str, bool),
}

fn fmt_clock(ms: i64) -> String {
    let s = (ms.max(0) + 999) / 1000;
    format!("{:02}:{:02}", s / 60, s % 60)
}

fn fmt_hhmm(ms: i64) -> String {
    match Local.timestamp_millis_opt(ms) {
        LocalResult::Single(t) | LocalResult::Ambiguous(t, _) => t.format("%H:%M").to_string(),
        LocalResult::None => "—".to_string(),
    }
}

pub fn tray_text(snap: &Snapshot) -> TrayView {
    match snap.phase {
        "focus" if snap.paused => {
            let c = fmt_clock(snap.remaining_ms.unwrap_or(0));
            TrayView {
                title: format!("Paused {c}"),
                tooltip: format!("Focus paused · {c} left"),
                primary: ("Resume", true),
                secondary: ("Finish now (partial)", true),
            }
        }
        "focus" => {
            let c = fmt_clock(snap.remaining_ms.unwrap_or(0));
            TrayView {
                title: c.clone(),
                tooltip: format!("Focus · {c} left"),
                primary: ("Pause", true),
                secondary: ("Finish now (partial)", true),
            }
        }
        "focusOver" => {
            let finish = fmt_hhmm(snap.gap_start_ms.unwrap_or(snap.now_ms));
            let badge = if snap.badge { " ●" } else { "" };
            let waiting = if snap.badge { " · break waiting" } else { "" };
            TrayView {
                title: format!("Done {finish}{badge}"),
                tooltip: format!("Focus done · 25 min complete · finished {finish}{waiting}"),
                primary: ("Start 5-minute break", true),
                secondary: ("Start next focus", true),
            }
        }
        "break" => {
            let c = fmt_clock(snap.remaining_ms.unwrap_or(0));
            TrayView {
                title: format!("Break {c}"),
                tooltip: format!("Break · {c} left"),
                primary: ("On break", false),
                secondary: ("Start focus", false),
            }
        }
        "gapPending" => TrayView {
            title: "Away?".into(),
            tooltip: "Answer keep or discard in the app".into(),
            primary: ("Keep or discard…", true),
            secondary: ("Start focus", false),
        },
        _ => TrayView {
            title: String::new(),
            tooltip: "Work Time · ready".into(),
            primary: ("Start focus", true),
            secondary: ("Finish now (partial)", false),
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayIconKind {
    Base,
    Badge,
}

pub fn tray_icon_kind(snap: &Snapshot) -> TrayIconKind {
    if snap.badge {
        TrayIconKind::Badge
    } else {
        TrayIconKind::Base
    }
}
