//! US-122 mini window: the same snapshot and clock as Today and Scene, one primary action,
//! Open app, and an On top switch. It never runs the timer itself: the button sends the action
//! it showed and the timer applies it only while it is still the phase's action.

use chrono::{Local, LocalResult, TimeZone};
use rune::{Cx, El, Icon, Tx, col, el, icon, row, text};
use work_time_core::mini::PrimaryAction;
use work_time_core::model::Snapshot;

use crate::Host;
use crate::style::{self, palette};

/// Two presses closer than this are one gesture (the button relabels between them).
pub const DOUBLE_PRESS_S: f64 = 0.5;

const FOCUS_MS: i64 = 25 * 60 * 1000;

/// The button's words and the action it sends; `None` while it is disabled (a break runs its
/// full 5 minutes).
pub fn primary(s: &Snapshot) -> (&'static str, Option<PrimaryAction>) {
    match s.phase {
        "idle" | "breakOver" => ("Start focus", Some(PrimaryAction::StartFocus)),
        "focus" if s.paused => ("Resume", Some(PrimaryAction::Resume)),
        "focus" => ("Pause", Some(PrimaryAction::Pause)),
        "focusOver" => ("Start 5-minute break", Some(PrimaryAction::StartBreak)),
        "gapPending" => ("Answer in app", Some(PrimaryAction::ShowMain)),
        "break" => ("On break", None),
        _ => ("Start focus", Some(PrimaryAction::StartFocus)),
    }
}

/// The phase label (Scene's `kind`).
pub fn kind(s: &Snapshot) -> &'static str {
    match s.phase {
        "focus" if s.paused => "Paused",
        "focus" => "Focus",
        "focusOver" => "Focus done",
        "break" => "Break",
        "breakOver" => "Break over",
        "gapPending" => "Away",
        _ => "Ready",
    }
}

/// The task line: the run's to-do, "Untitled" for an untitled run, or what the phase means.
pub fn task(s: &Snapshot) -> &str {
    match s.phase {
        "focus" | "focusOver" | "gapPending" => s.task_title.as_deref().unwrap_or("Untitled"),
        "break" => "Stand up, look far away",
        "breakOver" => "Break over · start when ready",
        _ => "No focus running",
    }
}

fn clock(ms: i64) -> String {
    let s = (ms.max(0) + 999) / 1000;
    format!("{:02}:{:02}", s / 60, s % 60)
}

/// Time left at `now`; a stopped 25:00 once focus is done or when nothing runs.
pub fn dial(s: &Snapshot, now: i64) -> String {
    match s.phase {
        "focus" if s.paused => clock(s.remaining_ms.unwrap_or(0)),
        "focus" => clock(s.deadline_ms.map_or(0, |d| d - now)),
        "break" => clock(s.break_deadline_ms.map_or(0, |d| d - now)),
        "gapPending" => clock(s.remaining_ms.unwrap_or(0)),
        _ => clock(FOCUS_MS),
    }
}

fn hhmm(ms: i64) -> String {
    match Local.timestamp_millis_opt(ms) {
        LocalResult::Single(t) | LocalResult::Ambiguous(t, _) => t.format("%H:%M").to_string(),
        LocalResult::None => "—".to_string(),
    }
}

/// The static completion line under the clock once focus is done.
pub fn detail(s: &Snapshot) -> Option<String> {
    (s.phase == "focusOver").then(|| match s.gap_start_ms {
        Some(at) => format!("25 min complete · finished {}", hhmm(at)),
        None => "25 min complete".to_string(),
    })
}

/// Press of the primary button showing `shown`, at `at` seconds (the window clock). The timer
/// applies it only while it is still the phase's action, so a click on a label the window drew
/// before a change elsewhere (the tray paused it) does nothing. One gesture is one action: a
/// second press within [`DOUBLE_PRESS_S`] does nothing.
pub fn press<S: Host>(s: &mut S, at: f64, shown: PrimaryAction) {
    let shell = s.shell_mut();
    if shell
        .last_mini_press
        .is_some_and(|last| at - last < DOUBLE_PRESS_S)
    {
        return;
    }
    shell.last_mini_press = Some(at);
    if let Some(link) = &shell.link {
        link.timer.mini_primary(shown);
    }
}

pub fn view<S: Host>(s: &S, cx: &mut Cx<S>) -> El {
    let p = palette();
    let shell = s.shell();
    let Some(snap) = shell.snapshot.as_ref() else {
        return col()
            .key("mini")
            .role("region")
            .label("Work Time mini window")
            .w_full()
            .h_full()
            .fill(p.paper);
    };
    let accent = match snap.phase {
        "focus" | "gapPending" => p.pip,
        "break" => p.break_a,
        _ => p.marker,
    };
    let now = cx
        .wall_time()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(snap.now_ms, |d| d.as_millis() as i64)
        .max(snap.now_ms);
    let (label, action) = primary(snap);
    let task_line = task(snap);
    let untitled = snap.task_title.is_none() && task_line == "Untitled";

    let mut kind_row = row()
        .key("mini/kind")
        .items_center()
        .gap(6.0)
        .min_w(0.0)
        .child(el().size(8.0, 8.0).radius(4.0).fill(accent).a11y_hidden())
        .child(
            text(kind(snap).to_uppercase())
                .font(style::KIND)
                .color(p.soft),
        );
    if snap.badge {
        kind_row = kind_row.child(
            text("· break waiting")
                .key("mini/badge")
                .font(style::KIND)
                .color(p.badge),
        );
    }

    let on = shell.mini.always_on_top;
    let switch = row()
        .key("mini/on-top")
        .role("switch")
        .label("On top")
        .checked(on)
        .focusable(true)
        .press_on_return()
        .disabled(shell.link.is_none())
        .items_center()
        .gap(8.0)
        .h(28.0)
        .on_press(|s: &mut S| {
            let next = !s.shell().mini.always_on_top;
            s.shell_mut().set_always_on_top(next);
        })
        .child(text("On top").font(style::SETTING).color(p.soft))
        .child(
            el().size(40.0, 24.0)
                .radius(12.0)
                .fill(if on { p.break_b } else { p.line2 })
                .child(
                    el().size(18.0, 18.0)
                        .radius(9.0)
                        .fill(p.surface)
                        .absolute(if on { 19.0 } else { 3.0 }, 3.0),
                ),
        );

    let top = row()
        .key("mini/top")
        .w_full()
        .items_center()
        .justify_between()
        .gap(8.0)
        .child(kind_row)
        .child(switch);

    let time = row().key("mini/clock").mt(2.0).child(
        text(dial(snap, now))
            .key("mini/time")
            .role("timer")
            .font(style::CLOCK_BIG)
            .color(p.ink)
            .px(2.0)
            .linear_gradient(
                std::f32::consts::PI,
                [
                    (0.0, rune::Color::TRANSPARENT),
                    (0.62, rune::Color::TRANSPARENT),
                    (0.62, p.marker_tint),
                    (1.0, p.marker_tint),
                ],
            ),
    );

    let task_text = text(task_line.to_string())
        .key("mini/task")
        .font(style::TASK)
        .color(if untitled { p.soft } else { p.ink })
        .truncate()
        .w_full();

    let icon_fill = if action.is_none() { p.soft } else { p.pill_dot };
    let pill = row()
        .key("mini/primary")
        .role("button")
        .label(label)
        .focusable(action.is_some())
        .press_on_return()
        .disabled(action.is_none())
        .h(42.0)
        .pl(5.0)
        .pr(16.0)
        .gap(8.0)
        .items_center()
        .radius(999.0)
        .fill(p.pill)
        .shadow(3.0, 0.0, rune::Color::BLACK)
        .opacity(if action.is_some() { 1.0 } else { 0.6 })
        .min_w(if snap.phase == "focus" { 128.0 } else { 0.0 })
        .on_press(move |s: &mut S, tx: &mut Tx| {
            if let Some(shown) = action {
                press(s, tx.clock(), shown);
            }
        })
        .child(
            row()
                .size(32.0, 32.0)
                .radius(16.0)
                .center()
                .fill(icon_fill)
                .a11y_hidden()
                .child(glyph(snap, action, p.pill)),
        )
        .child(text(label).font(style::PILL).color(rune::Color::WHITE));

    let open_app = row()
        .key("mini/open-app")
        .role("button")
        .label("Open app")
        .focusable(true)
        .press_on_return()
        .h(38.0)
        .px(14.0)
        .center()
        .radius(12.0)
        .fill(p.quiet)
        .on_press(|s: &mut S| s.shell().show_main())
        .child(text("Open app").font(style::BUTTON).color(p.ink));

    let mut body = col()
        .key("mini")
        .role("region")
        .label("Work Time mini window")
        .w_full()
        .h_full()
        .fill(p.paper)
        .border_sides([4.0, 0.0, 0.0, 0.0], accent)
        .border_layout()
        .pt(10.0)
        .px(14.0)
        .pb(14.0)
        .child(top)
        .child(time)
        .child(task_text.mt(6.0));
    if let Some(line) = detail(snap) {
        body = body.child(
            text(line)
                .key("mini/done")
                .font(style::DETAIL)
                .color(p.soft)
                .truncate()
                .mt(2.0),
        );
    }
    if let Some(msg) = &shell.failure {
        body = body.child(
            text(msg.clone())
                .key("mini/failure")
                .role("alert")
                .font(style::DETAIL)
                .color(p.badge)
                .truncate()
                .mt(2.0),
        );
    }
    body.child(el().grow(1.0)).child(
        row()
            .key("mini/acts")
            .w_full()
            .items_center()
            .gap(if snap.phase == "focusOver" { 6.0 } else { 8.0 })
            .child(pill)
            .child(el().grow(1.0))
            .child(open_app),
    )
}

// Main's `src/ui/icons.tsx` paths, the same ones `wt_ui::icons` ports.
static PLAY: Icon = Icon::svg(
    "wt-shell-play",
    r#"<svg viewBox="0 0 14 14" xmlns="http://www.w3.org/2000/svg"><path d="M3.5 1.5v11l9-5.5z" fill="currentColor"/></svg>"#,
);
static PAUSE: Icon = Icon::svg(
    "wt-shell-pause",
    r#"<svg viewBox="0 0 14 14" xmlns="http://www.w3.org/2000/svg"><rect x="2.5" y="1.5" width="3.2" height="11" rx="1" fill="currentColor"/><rect x="8.3" y="1.5" width="3.2" height="11" rx="1" fill="currentColor"/></svg>"#,
);
static CUP: Icon = Icon::svg(
    "wt-shell-cup",
    r#"<svg viewBox="0 0 16 16" xmlns="http://www.w3.org/2000/svg"><path d="M2.5 5h8.5v4.2A3.8 3.8 0 0 1 7.2 13h-.9a3.8 3.8 0 0 1-3.8-3.8zM11 6h1.2a1.8 1.8 0 0 1 0 3.6H11" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round"/></svg>"#,
);

/// Pause bars, a cup for the break, or a play triangle, in the pill's dot.
fn glyph(snap: &Snapshot, action: Option<PrimaryAction>, ink: rune::Color) -> El {
    let shape = match action {
        Some(PrimaryAction::Pause) => &PAUSE,
        Some(PrimaryAction::StartBreak) => &CUP,
        None if snap.phase == "break" => &CUP,
        _ => &PLAY,
    };
    icon(shape, 14.0).color(ink)
}
