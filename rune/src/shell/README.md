# work-time-shell

Work Time's desktop shell on Rune (NAU-423): app identity and one running copy, a main window that
hides on close and comes back, the tray, the mini window with Always on top, the quit-during-focus
question, and sleep/wake reconciliation. Everything runs over one timer.

It is a standalone crate (own `[workspace]` and `Cargo.lock`) like `rune/core` was before it
landed. It depends on `rune` (the same pinned rev) and `work-time-core` by path, and never on the
root crate. The root plugs it in through the small `Host` trait.

## How it works

- **One timer.** `TimerService` is a thread that owns the profile's `Engine` and is the only
  thing that changes it. It ticks once a second. The tray, the mini window, wake and clock-change
  hooks, quit, and (after integration) every screen send it commands through `TimerHandle`. After
  each change it hands the claimed alerts to the notification adapter (`AlertSink`) and records the
  results the adapter returns. It then publishes the snapshot to the windows
  (`AppHandle::update` → `Shell::receive`) and to the tray. SQLite never runs on the UI thread.
- **Launch alerts.** The timer thread opens the profile itself (`TimerService::open`), so the open,
  the migrations and the launch reconcile never run on the UI thread. `profile::open_profile`
  returns the alerts that reconcile claimed, and the timer delivers them to the `AlertSink` first,
  exactly once, before its first tick. If the data can't be opened, the windows still come up and
  show the failure.
- **Identity and one instance.** `identity::claim()` sets the app id `dev.naufaldi.worktime` (unchanged from the Tauri baseline, so existing data folders keep working) and calls `rune::single_instance`. A second launch returns false and exits. The
  running copy gets `on_reopen` and shows its main window, never the mini window alone.
- **Hide and reopen.** `App::keep_running`: closing the main or mini window hides it. The tray's Show
  Work Time, a second launch, Answer in app and Open app bring the main window back.
- **Tray.** The same items as main: the primary and secondary items from
  `work_time_core::tray::tray_text`, then Show Work Time, Mini window and Quit. The title and tooltip
  are the running clock. On Windows the icon carries the break-waiting badge. Picks run on the
  tray's thread and act on the phase the timer is in when the pick arrives.
- **Mini window.** One shared Rune window, key `mini`, 320×188, fixed size. Repeated opens reuse it.
  Its button sends the action it drew (bound when the view is built, not recomputed at click time),
  and the timer applies it only while it is still the phase's action
  (`work_time_core::mini::run_primary`). Two presses within 0.5 s count as one gesture.
  Always on top is saved per computer in `<data>/mini-window.json` before it is applied, and a new
  mini window opens with it.
- **Sleep and wake.** `on_power` (wake, unlock, session active) and `on_clock_change` reconcile at
  once. A focus that slept past the one-minute gap threshold becomes the keep/discard question in
  every surface. The 1 Hz tick catches it anyway if the OS sends no event.
- **Quit.** `on_quit_request_with_reason` defers the request to the timer thread and never waits on
  it. The timer then shows the question (P7, main's words) during a focus, or if it can't read the
  phase, and otherwise quits. Logging out quits without asking. `on_quit` runs `confirm_quit`, which closes an Outside-cycle gap and leaves
  a pending keep/discard question for the next launch.

## Root wiring (integration owner)

1. `rune/Cargo.toml`: add `"src/shell"` to workspace `members`, add
   `work-time-shell = { path = "src/shell" }`, and turn on Rune's `woff2` feature (the app's fonts
   are WOFF2; without it Rune drops them). Delete `src/shell/Cargo.lock` and the empty
   `[workspace]` table in `src/shell/Cargo.toml`.
2. `wiring::AppState`: add `pub shell: wt_shell::Shell` and `impl wt_shell::Host for AppState`
   (`shell`/`shell_mut` return it). Screens read `s.shell.snapshot` and send timer commands
   through `s.shell.timer()`.
3. `main.rs`:

   ```rust
   fn main() {
       if !wt_shell::identity::claim() {
           return;
       }
       let config = wt_shell::ShellConfig::local(wt_shell::lifecycle::data_dir(), notifier());
       let (app, running) = wt_shell::install(rune::App::new(app::spec()), config)
           .expect("couldn't open Work Time's data");
       app.run();
       running.finish();
   }
   ```

   `notifier()` is the notification adapter's `AlertSink`. `install` sets `keep_running`,
   `on_reopen`, `on_power`, `on_clock_change`, `on_quit_request_with_reason`, `on_quit` and
   `on_ready`. The root must not set those again afterwards.
4. `app.rs`: draw `wt_shell::quit::prompt(s, cx)` over the body when it returns `Some`. In
   `on_key`, call `wt_shell::quit::on_key(s, key)` first. Put a "Mini window" control in the bar
   that calls `s.shell.open_mini()` (main's header button).
5. Headless renders (`--snap`) skip the tray and the single-instance claim. Point
   `WORK_TIME_DATA_DIR` at a throwaway folder for them.

## Checks

```sh
cd rune/src/shell
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked                     # headless user flows over a real engine
cargo build --locked --example harness
bash e2e/linux-real-flow.sh ../../target/debug/examples/harness /tmp/wt-e2e /tmp/wt-shots
```

The real flow runs real windows under Xvfb and openbox, and reads and clicks the tray over the
session bus. It needs `Xvfb`, `openbox`, `dbus-daemon`, `gdbus`, `busctl`, `wmctrl`, `xdotool`,
`xprop` and ImageMagick `import`, and it takes about 80 s (it freezes the app for 65 s to stand in
for a sleep). The app's data goes in a fresh folder made inside the work dir.

## Not verified here

macOS and Windows at runtime: the menu-bar title, the Windows badge icon, the `NSStatusItem`
main-thread path, always-on-top stacking, single-instance pipes, and real power events. On Linux,
sleep is stood in for by freezing the process. A real logind suspend and a tray host drawing the
icon were not available.
