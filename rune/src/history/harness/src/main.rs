//! A window with only the History screen over a real profile folder, its engine owned by a
//! separate thread exactly as the shell's timer service will own it. Synthetic data only.
//!
//! - `history-demo` opens the window on `$WORK_TIME_DATA_DIR` (a fresh temp folder when unset),
//!   seeding a synthetic week when the profile is new.
//! - `HISTORY_DEMO_DELAY_MS` makes the owner answer that much later, to see a slow day.
//! - `--snap out.png --scene monday --settle --size 1100x720` renders headless; scenes are
//!   `today`, `monday`, `tuesday`, `empty` and `loading` (an answer that never arrives).

#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use chrono::{Local, NaiveDate, TimeZone};
use rune::{AppSpec, Cx, El, KeyEvent, Tx};
use work_time_core::engine::Engine;
use work_time_core::model::Snapshot;
use work_time_core::profile;
use work_time_core::water::WaterKind;
use work_time_history_harness::history::{self, HistoryReply, HistoryRequest, HistoryState, Host};

const MIN: i64 = 60_000;

fn at(d: u32, h: u32, m: u32) -> i64 {
    let naive = NaiveDate::from_ymd_opt(2026, 12, d)
        .and_then(|d| d.and_hms_opt(h, m, 0))
        .expect("a December 2026 time");
    Local
        .from_local_datetime(&naive)
        .earliest()
        .map(|t| t.timestamp_millis())
        .unwrap_or(0)
}

/// The demo's "now": Thursday 17 December 2026, 10:00 local.
fn now() -> i64 {
    at(17, 10, 0)
}

fn run(e: &mut Engine, from: i64, to: i64) {
    let mut t = from + 10_000;
    while t < to {
        e.tick(t).expect("tick");
        t += 10_000;
    }
    e.tick(to).expect("tick");
}

fn pomodoro(e: &mut Engine, start: i64, task: Option<String>, gap_min: i64) {
    e.start_focus(start, task).expect("start");
    let deadline = start + 25 * MIN;
    run(e, start, deadline + gap_min * MIN);
    e.start_break(deadline + gap_min * MIN).expect("break");
    run(e, deadline + gap_min * MIN, deadline + (gap_min + 6) * MIN);
}

/// A synthetic week: to-dos with made-up titles, focus, partial stops, breaks and drinks.
fn seed(e: &mut Engine) {
    let spec = e
        .task_create(at(14, 8, 30), "Write the onboarding spec", None)
        .expect("task");
    let review = e
        .task_create(at(14, 8, 31), "Review the pricing page copy", None)
        .expect("task");
    e.water_log(at(14, 8, 45), WaterKind::Drank, None)
        .expect("drink");
    pomodoro(e, at(14, 9, 0), Some(spec.clone()), 7);
    e.water_log(at(14, 10, 0), WaterKind::Drank, None)
        .expect("drink");
    pomodoro(e, at(14, 10, 30), Some(review.clone()), 0);
    e.task_set_done(at(14, 11, 30), &spec, true).expect("done");
    e.start_focus(at(15, 9, 0), None).expect("start");
    run(e, at(15, 9, 0), at(15, 9, 0) + 40_000);
    e.finish(at(15, 9, 0) + 40_000).expect("finish");
    e.start_focus(at(15, 14, 0), Some(review.clone()))
        .expect("start");
    run(e, at(15, 14, 0), at(15, 14, 18));
    e.finish(at(15, 14, 18)).expect("finish");
    e.tasks_archive(at(16, 9, 0), &[spec]).expect("archive");
    pomodoro(e, at(17, 8, 0), Some(review), 2);
    e.water_log(at(17, 9, 40), WaterKind::Drank, None)
        .expect("drink");
}

struct Demo {
    snapshot: Snapshot,
    history: HistoryState,
    to_owner: Sender<HistoryRequest>,
    from_owner: Receiver<(HistoryReply, Option<Snapshot>)>,
    /// Answers wait here instead of landing (the `loading` scene).
    hold: bool,
}

impl Host for Demo {
    fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }
    fn now_ms(&self) -> i64 {
        now()
    }
    fn history(&self) -> &HistoryState {
        &self.history
    }
    fn history_mut(&mut self) -> &mut HistoryState {
        &mut self.history
    }
    fn send(&mut self, request: HistoryRequest) {
        let _ = self.to_owner.send(request);
    }
}

fn data_dir() -> PathBuf {
    std::env::var_os("WORK_TIME_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::temp_dir().join(format!("work-time-history-demo-{}", std::process::id()))
        })
}

/// Opens the profile on its own thread, seeds it once, and answers requests in order.
fn start() -> Demo {
    let dir = profile::local_profile(&data_dir());
    let delay = std::env::var("HISTORY_DEMO_DELAY_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    let (to_owner, requests) = channel::<HistoryRequest>();
    let (replies, from_owner) = channel();
    let (ready, first) = channel();
    std::thread::spawn(move || {
        let (mut engine, _) = profile::open_profile(&dir, at(14, 8, 0)).expect("profile");
        if engine
            .history("2026-12-14", now())
            .map(|w| w.selected.entries.is_empty())
            == Ok(true)
        {
            seed(&mut engine);
        }
        let _ = ready.send(engine.snapshot(now()).expect("snapshot"));
        for request in requests {
            std::thread::sleep(Duration::from_millis(delay));
            let answer = history::execute(&mut engine, now(), request);
            if replies
                .send((answer.reply, answer.outcome.map(|o| o.snapshot)))
                .is_err()
            {
                break;
            }
        }
    });
    Demo {
        snapshot: first.recv().expect("the profile opened"),
        history: HistoryState::default(),
        to_owner,
        from_owner,
        hold: false,
    }
}

fn view(s: &Demo, cx: &mut Cx<Demo>) -> El {
    history::view(s, cx)
}

fn poll(s: &mut Demo, _: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    if !s.hold {
        while let Ok((reply, snapshot)) = s.from_owner.try_recv() {
            if let Some(next) = snapshot {
                s.snapshot = next;
            }
            changed |= history::receive(s, reply, tx);
        }
    }
    changed |= history::poll(s, tx);
    if s.history.is_waiting() {
        tx.wake_after(Duration::from_millis(16));
    }
    changed
}

/// Esc closes nothing here: the root owns "back to Today".
fn on_key(_: &mut Demo, _: &KeyEvent, _: &mut Tx) -> bool {
    false
}

fn main() {
    rune::run(AppSpec {
        fonts: wt_ui::typography::FONTS,
        families: wt_ui::typography::FAMILIES,
        poll: Some(poll),
        on_key: Some(on_key),
        scenes: &[
            ("today", |_| {}),
            ("monday", |s| s.history.pick_day("2026-12-14")),
            ("tuesday", |s| s.history.pick_day("2026-12-15")),
            ("empty", |s| s.history.pick_day("2026-12-16")),
            ("loading", |s| {
                s.history.pick_day("2026-12-14");
                s.hold = true;
            }),
        ],
        ..AppSpec::new("Work Time · History", (1100.0, 720.0), start, view)
    });
}
