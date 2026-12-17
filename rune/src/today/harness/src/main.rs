//! A window with only the Today screen, on a real in-memory engine and synthetic to-dos, so
//! every Today state renders headless before the root wires it in:
//! `today-demo --snap out.png --scene focus --settle --size 1100x720`, with `--script` for
//! states a person reaches by pressing (the edit dialog, the Archive panel).

#![forbid(unsafe_code)]

use chrono::{Local, TimeZone};
use rune::{AppSpec, Cx, El, Tx};
use work_time_core::commands;
use work_time_core::engine::Engine;
use work_time_core::model::{CommandError, Snapshot};
use work_time_today_harness::today::{self, Host, TodayCommand, TodayState};

struct Demo {
    engine: Engine,
    snapshot: Snapshot,
    now: i64,
    today: TodayState,
}

impl Host for Demo {
    fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }
    fn now_ms(&self) -> i64 {
        self.now
    }
    fn today(&self) -> &TodayState {
        &self.today
    }
    fn today_mut(&mut self) -> &mut TodayState {
        &mut self.today
    }
    fn run(&mut self, command: TodayCommand) -> Result<(), CommandError> {
        let out = today::execute(&mut self.engine, self.now, &command)?;
        self.snapshot = out.snapshot;
        Ok(())
    }
    fn open_scene(&mut self) {}
}

fn at(day: u32, h: u32, m: u32) -> i64 {
    Local
        .with_ymd_and_hms(2026, 12, day, h, m, 0)
        .earliest()
        .map(|t| t.timestamp_millis())
        .unwrap_or(0)
}

impl Demo {
    fn new(now: i64) -> Demo {
        let engine = Engine::open_in_memory(now).expect("engine");
        let snapshot = engine.snapshot(now).expect("snapshot");
        Demo {
            engine,
            snapshot,
            now,
            today: TodayState::default(),
        }
    }
    fn cmd(&mut self, c: TodayCommand) {
        self.run(c).expect("command");
    }
    /// Moves the clock forward the way the root's poll does: a tick every 10 seconds.
    fn advance_to(&mut self, to: i64) {
        while self.now < to {
            self.now = (self.now + 10_000).min(to);
            self.snapshot = commands::tick(&mut self.engine, self.now)
                .expect("tick")
                .snapshot;
        }
    }
    fn add(&mut self, title: &str, estimate: i64) -> String {
        let known: Vec<String> = self.snapshot.tasks.iter().map(|t| t.id.clone()).collect();
        self.cmd(TodayCommand::AddTask {
            title: title.into(),
            estimate,
        });
        self.snapshot
            .tasks
            .iter()
            .find(|t| !known.contains(&t.id))
            .map(|t| t.id.clone())
            .expect("added")
    }
    fn seed(&mut self) -> Vec<String> {
        let ids = vec![
            self.add("Draft the Q1 handover notes", 2),
            self.add("Review PR #214 feedback", 2),
            self.add("Write the weekly update", 3),
            self.add("Book the dentist", 1),
        ];
        self.cmd(TodayCommand::SetDone {
            task_id: ids[3].clone(),
            done: true,
        });
        ids
    }
}

fn list() -> Demo {
    let mut d = Demo::new(at(17, 9, 0));
    d.seed();
    d
}

fn empty(s: &mut Demo) {
    *s = Demo::new(at(17, 9, 0));
}

fn focus(s: &mut Demo) {
    let mut d = list();
    let id = d.snapshot.tasks[0].id.clone();
    d.cmd(TodayCommand::StartFocus { task_id: Some(id) });
    d.advance_to(at(17, 9, 4) + 29_000);
    *s = d;
}

fn paused(s: &mut Demo) {
    focus(s);
    s.cmd(TodayCommand::Pause);
}

fn untitled(s: &mut Demo) {
    let mut d = list();
    d.cmd(TodayCommand::StartFocus { task_id: None });
    d.advance_to(at(17, 9, 2));
    *s = d;
}

fn complete(s: &mut Demo) {
    let mut d = list();
    let id = d.snapshot.tasks[0].id.clone();
    d.cmd(TodayCommand::StartFocus { task_id: Some(id) });
    d.advance_to(at(17, 9, 26));
    *s = d;
}

fn on_break(s: &mut Demo) {
    complete(s);
    s.cmd(TodayCommand::StartBreak);
    s.advance_to(at(17, 9, 27) + 30_000);
}

fn next_day(s: &mut Demo) {
    let mut d = Demo::new(at(16, 15, 0));
    let ids = d.seed();
    d.cmd(TodayCommand::StartFocus {
        task_id: Some(ids[0].clone()),
    });
    d.advance_to(at(16, 15, 25) + 5_000);
    d.cmd(TodayCommand::StartBreak);
    d.advance_to(at(16, 15, 31));
    d.now = at(17, 9, 0);
    d.snapshot = commands::tick(&mut d.engine, d.now).expect("tick").snapshot;
    d.add("Plan the offsite agenda", 2);
    *s = d;
}

fn receipt(s: &mut Demo) {
    let mut d = Demo::new(at(16, 23, 30));
    let ids = d.seed();
    d.cmd(TodayCommand::StartFocus {
        task_id: Some(ids[1].clone()),
    });
    d.advance_to(at(16, 23, 55) + 5_000);
    d.now = at(17, 9, 0);
    d.snapshot = commands::tick(&mut d.engine, d.now).expect("tick").snapshot;
    *s = d;
}

/// The morning after Start fresh: everything from yesterday is in Archive.
fn archived(s: &mut Demo) {
    next_day(s);
    let ids = s.snapshot.older_task_ids.clone();
    s.cmd(TodayCommand::Archive { task_ids: ids });
}

fn long(s: &mut Demo) {
    let mut d = list();
    let title = "Draft the Q1 handover notes for the Tuesday leadership review and follow up with the platform team about launch dates";
    let id = d.add(title, 4);
    d.add(
        "Reply to Anneliese-Marguerite Vanderberg-Oyelaran about the venue",
        2,
    );
    d.cmd(TodayCommand::StartFocus { task_id: Some(id) });
    d.advance_to(at(17, 9, 1));
    *s = d;
}

fn view(s: &Demo, cx: &mut Cx<Demo>) -> El {
    today::view(s, cx)
}

fn poll(_: &mut Demo, _: f64, _: &mut Tx) -> bool {
    false
}

fn main() {
    rune::run(AppSpec {
        fonts: wt_ui::typography::FONTS,
        families: wt_ui::typography::FAMILIES,
        poll: Some(poll),
        scenes: &[
            ("list", |_| {}),
            ("empty", empty),
            ("focus", focus),
            ("paused", paused),
            ("untitled", untitled),
            ("complete", complete),
            ("break", on_break),
            ("next-day", next_day),
            ("receipt", receipt),
            ("archived", archived),
            ("long", long),
        ],
        ..AppSpec::new("Work Time · Today", (1100.0, 720.0), list, view)
    });
}
