//! A real-window harness for the shell's Linux real flow (`e2e/linux-real-flow.sh`): a bare main
//! window with the shell installed exactly as the root will install it. Not shipped.
//!
//! ```sh
//! WORK_TIME_DATA_DIR=/tmp/wt cargo run --example harness
//! ```

use rune::{App, AppSpec, Cx, El, KeyEvent, Tx, col, row, text};
use work_time_core::model::Alert;
use wt_shell::{AlertSink, Host, Shell, ShellConfig};

#[derive(Default)]
struct State {
    shell: Shell,
}

impl Host for State {
    fn shell(&self) -> &Shell {
        &self.shell
    }
    fn shell_mut(&mut self) -> &mut Shell {
        &mut self.shell
    }
}

/// Stands in for the notification adapter (NAU's own issue): logs each alert and records
/// nothing, so no alert is ever marked sent here.
struct LogAlerts;

impl AlertSink for LogAlerts {
    fn deliver(&mut self, alerts: &[Alert]) -> Vec<(String, &'static str)> {
        for a in alerts {
            eprintln!("harness: alert {}", a.key());
        }
        Vec::new()
    }
}

const FONTS: &[&[u8]] = &[
    include_bytes!("../../../ui/assets/fonts/figtree.woff2"),
    include_bytes!("../../../ui/assets/fonts/bricolage-grotesque.woff2"),
    include_bytes!("../../../ui/assets/fonts/fredoka.woff2"),
];

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let phase = s
        .shell
        .snapshot
        .as_ref()
        .map_or("loading", |snap| snap.phase);
    let mut root = col()
        .key("harness")
        .w_full()
        .h_full()
        .fill(rune::hex("#f6f2e9").unwrap_or(rune::Color::WHITE))
        .padding(24.0)
        .gap(12.0)
        .child(text(format!("phase: {phase}")).key("harness/phase"))
        .child(
            row()
                .key("harness/mini")
                .role("button")
                .label("Mini window")
                .focusable(true)
                .press_on_return()
                .h(36.0)
                .px(14.0)
                .center()
                .radius(10.0)
                .fill(rune::hex("#f1ebdd").unwrap_or(rune::Color::WHITE))
                .on_press(|s: &mut State| s.shell.open_mini())
                .child(text("Mini window")),
        );
    if let Some(prompt) = wt_shell::quit::prompt(s, cx) {
        root = root.child(prompt);
    }
    root
}

fn on_key(s: &mut State, key: &KeyEvent, _: &mut Tx) -> bool {
    wt_shell::quit::on_key(s, key)
}

fn main() {
    if !wt_shell::identity::claim() {
        eprintln!("harness: another copy is running; it was asked to show its window");
        return;
    }
    let spec = AppSpec {
        on_key: Some(on_key),
        fonts: FONTS,
        families: ("Figtree Light", "ui-monospace"),
        ..AppSpec::new(
            wt_shell::identity::TITLE,
            (720.0, 520.0),
            State::default,
            view,
        )
    };
    let config = ShellConfig::local(wt_shell::lifecycle::data_dir(), Box::new(LogAlerts));
    let (app, running) = wt_shell::install(App::new(spec), config).expect("shell install");
    eprintln!("harness: ready pid {}", std::process::id());
    app.run();
    running.finish();
    eprintln!("harness: exited");
}
