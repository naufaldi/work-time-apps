//! Timings of everyday interactions on the whole app, over a normal and a well-used profile.
//! Ignored by default: run it alone on an optimized build and compare two revisions on one machine.
//!
//! `cargo test --locked --release --lib perf:: -- --ignored --nocapture --test-threads 1`

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use rune::{Key, KeyEvent, Mods};
use work_time_core::commands::StartFocusArgs;
use work_time_core::profile;

use crate::engine::Command;
use crate::harness::{MIN, Rig, T0, local, temp_dir};
use crate::wiring::{Event, Surface, dispatch};

const SAMPLES: usize = 200;
const FRAME: f64 = 1.0 / 60.0;

/// A profile with `open` and `done` to-dos and `sessions` finished focuses spread over them.
fn rig(open: usize, done: usize, sessions: usize) -> Rig {
    let base = temp_dir();
    let start = T0 - 3 * 60 * MIN;
    let (mut e, _) = profile::open_profile(&local(&base), start).unwrap();
    let ids: Vec<String> = (0..open + done)
        .map(|i| {
            let title = format!("To-do {i}: review the quarterly launch checklist");
            e.task_create(start + i as i64, &title, Some(1 + i as i64 % 4))
                .unwrap()
        })
        .collect();
    for i in 0..sessions {
        let at = start + (i as i64 + 1) * 10_000;
        e.start_focus(at, Some(ids[i % ids.len()].clone())).unwrap();
        e.finish(at + 9_000).unwrap();
    }
    for id in &ids[open..] {
        e.task_set_done(T0 - MIN, id, true).unwrap();
    }
    drop(e);
    Rig::launch(&base, T0)
}

fn report(name: &str, mut samples: Vec<Duration>) {
    samples.sort();
    let ms = |q: usize| samples[(samples.len() - 1) * q / 100].as_secs_f64() * 1000.0;
    println!(
        "{name}: n={} p50={:.3}ms p95={:.3}ms max={:.3}ms",
        samples.len(),
        ms(50),
        ms(95),
        ms(100)
    );
}

/// Times `act` and the frame that shows it, and checks the window really drew again.
fn drawn(rig: &mut Rig, act: impl FnOnce(&mut Rig)) -> Duration {
    let before = rig.rt.stats.rebuilds;
    let began = Instant::now();
    act(rig);
    rig.rt.frame(FRAME);
    let took = began.elapsed();
    assert!(rig.rt.stats.rebuilds > before, "nothing was drawn");
    rig.settle();
    took
}

fn measure(profile: &str, open: usize, done: usize, sessions: usize) {
    let mut rig = rig(open, done, sessions);
    rig.rt.click("today/add-input");
    rig.settle();
    let mut typing = Vec::new();
    for _ in 0..SAMPLES {
        typing.push(drawn(&mut rig, |rig| {
            rig.rt.key(KeyEvent {
                key: Key::Text("a".into()),
                mods: Mods::default(),
            });
        }));
    }
    report(&format!("{profile} / type a letter in quick add"), typing);

    let mut opening = Vec::new();
    for _ in 0..SAMPLES {
        dispatch(&mut rig.rt.state, Event::Navigate(Surface::Scene));
        rig.rt.invalidate();
        rig.settle();
        opening.push(drawn(&mut rig, |rig| {
            rig.rt.click_by_role("radio", "Today")
        }));
    }
    report(&format!("{profile} / open Today from Scene"), opening);

    let task = rig.rt.state.snapshot().unwrap().tasks[0].id.clone();
    dispatch(
        &mut rig.rt.state,
        Event::Engine(Command::StartFocus(StartFocusArgs {
            task_id: Some(task),
            category: None,
        })),
    );
    rig.sync();
    let (mut engine, mut window) = (Vec::new(), Vec::new());
    for _ in 0..SAMPLES {
        rig.clock.fetch_add(1_000, Ordering::SeqCst);
        let began = Instant::now();
        rig.timer().reconcile();
        rig.timer().read_wait(|_, _| ()).unwrap();
        engine.push(began.elapsed());
        window.push(drawn(&mut rig, |_| {}));
    }
    report(&format!("{profile} / focus second, timer thread"), engine);
    report(&format!("{profile} / focus second, window"), window);
}

#[test]
#[ignore = "a benchmark, not a check"]
fn everyday_interactions() {
    measure("normal (12 to-dos, 40 sessions)", 10, 2, 40);
    measure("large (240 to-dos, 600 sessions)", 20, 220, 600);
}
