//! A window with the Water screen (or a blank stand-in surface showing only the header and the
//! "Water?" card) over a real profile folder, its engine owned by a separate thread that ticks
//! once a second exactly as the shell's timer service will. Synthetic data only.
//!
//! - `water-demo` opens `$WORK_TIME_DATA_DIR` (a fresh temp folder when unset). A profile it
//!   creates is seeded with `WATER_DEMO_SEED` (`empty`, `day`, `unknown`, `drinks-target`,
//!   `ml-target`, `nudge`, `timed`); it never writes demo data into an existing profile.
//! - `--seed-only` creates and seeds the profile, then exits (for main's preview bridge).
//! - `--snap out.png --scene water --settle --size 1100x720` renders headless; scenes are
//!   `water`, `servings`, `guide`, `folds` (both open) and `other` (another surface: header and
//!   card only).

#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

use rune::{AppSpec, Cx, El, Key, KeyEvent, Tx, col, el, row, text};
use work_time_core::engine::Engine;
use work_time_core::model::Snapshot;
use work_time_core::profile;
use work_time_water_harness::water::{self, Host, WaterReply, WaterRequest, WaterState};

const MIN: i64 = 60_000;

fn now() -> i64 {
    let off = std::env::var("WATER_DEMO_OFFSET_MS")
        .ok()
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0);
    chrono::Utc::now().timestamp_millis() + off
}

/// Synthetic drinks and settings, relative to now.
fn seed(e: &mut Engine, kind: &str, now: i64) {
    use work_time_core::water::{DrinkInput, WaterKind};
    let amount = |ml: i64| DrinkInput {
        serving_id: None,
        ml: Some(ml),
        name: None,
    };
    let serving = |id: &str| DrinkInput {
        serving_id: Some(id.into()),
        ml: None,
        name: None,
    };
    match kind {
        "empty" => {}
        "nudge" => {
            e.start_focus(now - 31 * MIN, None).expect("focus");
            let mut t = now - 31 * MIN;
            while t < now - MIN {
                t += 10_000;
                e.tick(t).expect("tick");
            }
            e.start_break(now - MIN).expect("break");
            e.tick(now).expect("tick");
        }
        _ => {
            e.water_drink(now - 150 * MIN, WaterKind::Drank, None, &serving("glass"))
                .expect("drink");
            e.water_drink(now - 95 * MIN, WaterKind::Drank, None, &serving("mug"))
                .expect("drink");
            e.water_drink(now - 20 * MIN, WaterKind::Drank, None, &amount(180))
                .expect("drink");
            match kind {
                "drinks-target" => e.water_target(Some(6), None).expect("target"),
                "ml-target" => e.water_target(None, Some(2000)).expect("target"),
                "timed" => {
                    let s = work_time_core::water::WaterSettings {
                        timed_min: Some(30),
                        ..Default::default()
                    };
                    e.water_settings(now, s).expect("timed");
                    e.water_hours(Some((9 * 60, 18 * 60))).expect("hours");
                }
                _ => {}
            }
        }
    }
}

struct Demo {
    snapshot: Snapshot,
    water: WaterState,
    water_shown: bool,
    to_owner: Sender<WaterRequest>,
    from_owner: Receiver<Msg>,
}

enum Msg {
    Snapshot(Box<Snapshot>),
    Reply(WaterReply),
}

impl Host for Demo {
    fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }
    fn now_ms(&self) -> i64 {
        self.snapshot.now_ms
    }
    fn water(&self) -> &WaterState {
        &self.water
    }
    fn water_mut(&mut self) -> &mut WaterState {
        &mut self.water
    }
    fn send(&mut self, request: WaterRequest) {
        let _ = self.to_owner.send(request);
    }
    fn water_shown(&self) -> bool {
        self.water_shown
    }
    fn open_water(&mut self) {
        self.water_shown = true;
    }
}

fn data_dir() -> PathBuf {
    std::env::var_os("WORK_TIME_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::temp_dir().join(format!("work-time-water-demo-{}", std::process::id()))
        })
}

fn open() -> Engine {
    let dir = profile::local_profile(&data_dir());
    let fresh = !dir.exists();
    let (mut engine, _) = profile::open_profile(&dir, now()).expect("profile");
    if fresh {
        let kind = std::env::var("WATER_DEMO_SEED").unwrap_or_else(|_| "empty".into());
        seed(&mut engine, &kind, now());
        if kind == "unknown" {
            let oldest = engine.snapshot(now()).expect("snapshot").water.drinks;
            drop(engine);
            if let Some(d) = oldest.last() {
                let db = dir.join("work-time.db");
                let c = rusqlite::Connection::open(&db).expect("db");
                c.execute(
                    "UPDATE water SET ml = NULL, name = NULL WHERE id = ?1",
                    [&d.id],
                )
                .expect("forget the amount");
            }
            let (e, _) = profile::open_profile(&dir, now()).expect("profile");
            return e;
        }
    }
    engine
}

/// The owner thread: one funnel for requests and the once-a-second tick.
fn start() -> Demo {
    let (to_owner, requests) = channel::<WaterRequest>();
    let (out, from_owner) = channel();
    let (ready, first) = channel();
    std::thread::spawn(move || {
        let mut engine = open();
        let _ = ready.send(engine.snapshot(now()).expect("snapshot"));
        loop {
            match requests.recv_timeout(Duration::from_secs(1)) {
                Ok(request) => {
                    let answer = water::execute(&mut engine, now(), request);
                    if let Some(o) = answer.outcome {
                        let _ = out.send(Msg::Snapshot(Box::new(o.snapshot)));
                    }
                    if out.send(Msg::Reply(answer.reply)).is_err() {
                        break;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    let _ = engine.tick(now());
                    if let Ok(s) = engine.snapshot(now())
                        && out.send(Msg::Snapshot(Box::new(s))).is_err()
                    {
                        break;
                    }
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
    });
    Demo {
        snapshot: first.recv().expect("the profile opened"),
        water: WaterState::default(),
        water_shown: true,
        to_owner,
        from_owner,
    }
}

fn view(s: &Demo, cx: &mut Cx<Demo>) -> El {
    let ui = wt_ui::Ui::install(cx);
    let surface = if s.water_shown {
        water::view(s, cx)
    } else {
        let mut layer = Vec::new();
        water::overlay(s, &ui, &mut layer);
        wt_ui::with_layer(
            col()
                .w_full()
                .h_full()
                .fill(ui.c.paper)
                .center()
                .child(text("Another surface").color(ui.c.soft)),
            layer,
        )
    };
    let back = wt_ui::Button::new(
        "demo/back",
        if s.water_shown {
            "Other surface"
        } else {
            "Water"
        },
    )
    .ghost()
    .on_press(|s: &mut Demo| s.water_shown = !s.water_shown)
    .build(&ui);
    el().w_full().h_full().child(surface).child(
        row()
            .absolute(0.0, 0.0)
            .w_full()
            .h(60.0)
            .px(18.0)
            .gap(12.0)
            .items_center()
            .fill(ui.c.paper.alpha(0.92))
            .child(text("Work Time").font(wt_ui::typography::BRAND))
            .child(el().grow(1.0))
            .child(back)
            .child(water::header(s, &ui)),
    )
}

fn poll(s: &mut Demo, _: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    while let Ok(msg) = s.from_owner.try_recv() {
        changed |= match msg {
            Msg::Snapshot(next) => {
                let draw = *next != s.snapshot;
                s.snapshot = *next;
                draw
            }
            Msg::Reply(reply) => water::receive(s, reply, tx),
        };
    }
    changed |= water::poll(s, tx);
    tx.wake_after(Duration::from_millis(if s.water.is_waiting() {
        16
    } else {
        250
    }));
    changed
}

fn on_key(s: &mut Demo, key: &KeyEvent, _: &mut Tx) -> bool {
    if key.key == Key::Escape && s.water_shown {
        s.water_shown = false;
        return true;
    }
    false
}

fn main() {
    if std::env::args().any(|a| a == "--seed-only") {
        drop(open());
        return;
    }
    rune::run(AppSpec {
        fonts: wt_ui::typography::FONTS,
        families: wt_ui::typography::FAMILIES,
        poll: Some(poll),
        on_key: Some(on_key),
        scenes: &[
            ("water", |_| {}),
            ("servings", |s| water::open_servings(&mut s.water)),
            ("guide", |s| water::open_guide(&mut s.water)),
            ("folds", |s| {
                water::open_servings(&mut s.water);
                water::open_guide(&mut s.water);
            }),
            ("other", |s| s.water_shown = false),
        ],
        ..AppSpec::new("Work Time · Water", (1100.0, 720.0), start, view)
    });
}
