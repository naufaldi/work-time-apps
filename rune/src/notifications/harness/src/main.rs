//! A window with only the header bell over the real [\`Notifications\`] service, so every state
//! renders headless before the root wires it in, and a real-window Linux flow:
//!
//! - \`notifications-demo --snap out.png --scene allowed --script open.txt --settle --size 1120x760\`
//!   draws one state over a stand-in operating system (scenes: \`allowed\`, \`off\`,
//!   \`blocked-windows\`, \`ask-macos\`, \`denied-linux\`, \`unavailable-linux\`).
//! - \`WORK_TIME_DATA_DIR=<dir> notifications-demo --real\` runs the real thing: the shell's timer
//!   and tray over a real profile, the alert sink and the bell on \`rune-notify\`. Keys: \`f\` start
//!   focus, \`b\` start break. Test-only: \`<dir>/clock-offset-ms\` moves the timer's clock.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use rune::{App, AppSpec, Cx, El, Key, KeyEvent, Tx, col, el, row, text};
use rune_notify::Permission;
use work_time_core::notify::AlertMessage;
use work_time_notifications_harness::notifications::{
    self as notify, Host, Notifications, NotifyState, Os,
};
use wt_shell::{Shell, ShellConfig};

/// The demo's stand-in operating system: one fixed answer, takes every post.
struct Scripted(Mutex<Option<Permission>>);

impl Os for Scripted {
    fn permission(&self, _: bool) -> Option<Permission> {
        *self.0.lock().unwrap()
    }
    fn post(&self, _: &str, _: &AlertMessage) -> bool {
        true
    }
    fn open_settings(&self) -> Result<(), String> {
        Ok(())
    }
}

struct Demo {
    notify: NotifyState,
    shell: Shell,
    real: bool,
}

impl Host for Demo {
    fn notifications(&self) -> &NotifyState {
        &self.notify
    }
    fn notifications_mut(&mut self) -> &mut NotifyState {
        &mut self.notify
    }
}

impl wt_shell::Host for Demo {
    fn shell(&self) -> &Shell {
        &self.shell
    }
    fn shell_mut(&mut self) -> &mut Shell {
        &mut self.shell
    }
}

static LIVE: OnceLock<Notifications> = OnceLock::new();

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("wt-notify-demo-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("demo folder");
    dir
}

fn scripted(platform: &'static str, answer: Option<Permission>, on: bool) -> NotifyState {
    let dir = scratch(platform);
    let n = Notifications::new(&dir, Arc::new(Scripted(Mutex::new(answer))), platform);
    if !on {
        n.set_enabled(false);
        wait(&n);
    }
    let state = NotifyState::new(n.clone());
    wait(&n);
    state
}

fn wait(n: &Notifications) {
    let end = Instant::now() + Duration::from_secs(5);
    while n.panel().is_none_or(|p| p.busy) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn demo() -> Demo {
    let notify = match LIVE.get() {
        Some(n) => NotifyState::new(n.clone()),
        None => scripted("other", Some(Permission::Allowed), true),
    };
    Demo {
        notify,
        shell: Shell::default(),
        real: LIVE.get().is_some(),
    }
}

fn set(s: &mut Demo, state: NotifyState) {
    s.notify = state;
    notify::sync(&mut s.notify);
}

fn allowed(s: &mut Demo) {
    set(s, scripted("other", Some(Permission::Allowed), true));
}
fn off(s: &mut Demo) {
    set(s, scripted("other", Some(Permission::Allowed), false));
}
fn blocked_windows(s: &mut Demo) {
    set(s, scripted("windows", Some(Permission::Denied), true));
}
fn ask_macos(s: &mut Demo) {
    set(s, scripted("macos", Some(Permission::NotDetermined), true));
}
fn denied_linux(s: &mut Demo) {
    set(s, scripted("other", Some(Permission::Denied), true));
}
fn unavailable_linux(s: &mut Demo) {
    set(s, scripted("other", Some(Permission::Unavailable), true));
}

fn view(s: &Demo, cx: &mut Cx<Demo>) -> El {
    let ui = wt_ui::Ui::install(cx);
    let mut layer = Vec::new();
    let bar = row()
        .key("bar")
        .w_full()
        .h(56.0)
        .px(18.0)
        .gap(12.0)
        .center_y()
        .fill(ui.c.paper)
        .child(
            text("Work Time")
                .font(wt_ui::typography::BRAND)
                .color(ui.c.ink),
        )
        .child(el().grow(1.0))
        .child(notify::bell(s, &ui, &mut layer));
    let mut page = col()
        .w_full()
        .h_full()
        .fill(ui.c.paper)
        .child(wt_ui::display::ruled_paper(&ui, ui.height).absolute(0.0, 0.0))
        .child(bar);
    if s.real {
        let phase = s
            .shell
            .snapshot
            .as_ref()
            .map_or("loading", |snap| snap.phase);
        page = page.child(
            col().px(24.0).pt(24.0).child(
                text(format!("phase: {phase} · f starts focus, b starts break"))
                    .key("demo/phase")
                    .font(wt_ui::typography::BODY)
                    .color(ui.c.soft),
            ),
        );
    }
    wt_ui::with_layer(page, layer)
}

fn poll(s: &mut Demo, _: f64, _: &mut Tx) -> bool {
    let changed = notify::sync(&mut s.notify);
    if changed
        && s.real
        && let Some(p) = s.notify.panel().filter(|p| !p.busy)
    {
        eprintln!(
            "notifications-demo: status {}",
            notify::copy::status(&p.view).line
        );
    }
    changed
}

fn setup(s: &mut Demo, waker: rune::Waker) {
    s.notify.live().set_waker(waker);
}

fn on_key(s: &mut Demo, key: &KeyEvent, _: &mut Tx) -> bool {
    if wt_shell::quit::on_key(s, key) {
        return true;
    }
    let Some(timer) = s.shell.timer() else {
        return false;
    };
    match &key.key {
        Key::Text(t) if t == "f" => timer.apply(|e, now| e.start_focus(now, None)),
        Key::Text(t) if t == "b" => timer.apply(|e, now| e.start_break(now)),
        _ => return false,
    }
    true
}

fn offset_clock(dir: &Path) -> wt_shell::timer::Clock {
    let file = dir.join("clock-offset-ms");
    Arc::new(move || {
        let offset = std::fs::read_to_string(&file)
            .ok()
            .and_then(|v| v.trim().parse::<i64>().ok())
            .unwrap_or(0);
        (wt_shell::timer::system_clock())() + offset
    })
}

fn spec() -> AppSpec<Demo> {
    AppSpec {
        fonts: wt_ui::typography::FONTS,
        families: wt_ui::typography::FAMILIES,
        poll: Some(poll),
        setup: Some(setup),
        on_key: Some(on_key),
        scenes: &[
            ("allowed", allowed),
            ("off", off),
            ("blocked-windows", blocked_windows),
            ("ask-macos", ask_macos),
            ("denied-linux", denied_linux),
            ("unavailable-linux", unavailable_linux),
        ],
        ..AppSpec::new("Work Time", (1120.0, 760.0), demo, view)
    }
}

fn main() {
    if std::env::args().nth(1).as_deref() != Some("--real") {
        rune::run(spec());
        return;
    }
    if !wt_shell::identity::claim() {
        return;
    }
    if let Err(e) = notify::register_identity() {
        eprintln!("notifications-demo: identity: {e}");
    }
    let data = wt_shell::lifecycle::data_dir();
    std::fs::create_dir_all(&data).expect("data folder");
    let live = Notifications::local(&data);
    let _ = LIVE.set(live.clone());
    let mut config = ShellConfig::local(data.clone(), Box::new(live.sink()));
    config.clock = offset_clock(&data);
    let (app, running) = wt_shell::install(App::new(spec()), config).expect("shell install");
    eprintln!("notifications-demo: ready pid {}", std::process::id());
    app.run();
    running.finish();
}
