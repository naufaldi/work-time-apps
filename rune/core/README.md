# work-time-core

Work Time's timer, to-do ledger and data engine as a plain Rust crate: no desktop shell, no
network and no operating-system calls. Every surface — the main window, tray, mini window or a
test — drives the same rules here.

Ported from the Tauri baseline at `b0015af` (`src-tauri/src`). `model.rs`, `engine.rs`,
`water.rs`, `history.rs`, `export.rs` and the migration SQL in `db.rs` / `sync_schema.rs` are
the baseline sources unchanged. The rest is the baseline logic with the Tauri calls removed,
plus the typed boundary in `commands.rs`.

## Modules

| Module              | What it owns                                                                                                                                                   |
| ------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `engine`            | The single owner of the timer phase: reconcile, credit, gap keep/discard, tasks, effort, archive, categories, scenery.                                         |
| `water`             | Drink logging, servings, targets, work hours, Undo, and the two reminder kinds (break card and timed).                                                         |
| `history`, `export` | The read models over finished work: the week strip and day timeline, and CSV/JSON exports.                                                                     |
| `db`, `sync_schema` | The eight migrations and the sync tables and change-capture triggers they install.                                                                             |
| `profile`           | Where each account's database lives, profile switching, and sign-out cleanup with an unfinished-cleanup marker.                                                |
| `notify`            | Alert words (`alert_message`, `test_message`), the delivery boundary (`Notifier`, `dispatch`), the per-computer switch (`NotifyPrefs`), permission view types. |
| `mini`, `tray`      | The mini window's one primary action (`primary_action`, `run_primary`, `MiniPrefs`) and the tray text (`tray_text`, `tray_icon_kind`).                         |
| `commands`          | The typed boundary every surface calls: argument structs (camelCase, unknown fields refused) and one function per command.                                     |

## What the shell must do

1. Open a profile with `profile::open_profile(dir, now)` (creates the folder, migrates, runs the
   first `launch` reconcile). It returns `(engine, launch_alerts)`: deliver those alerts the
   same way as a command's, since the engine has already claimed them at most once and later
   ticks never repeat them. A break that ended while the app was closed is suppressed at launch
   and adds no alert. `Engine::launch` runs exactly once per launch.
2. Tick once a second through `commands::tick(&mut engine, now)`. Each command returns
   `Outcome { alerts, snapshot }`.
3. For each alert, send `notify::alert_message(&alert)` through the OS unless the switch is off
   (default on). Use `notify::dispatch(&alerts, enabled, &notifier)` and then
   `engine.record_alert_result(key, result)` for every `(key, result)` it returns. On macOS,
   before sending a `FocusStarted` alert, ask for permission when it is `NotDetermined`.
4. Publish the snapshot to every surface and update the tray/mini window from it.
5. On quit, call `commands::confirm_quit` first. Swapping profiles goes through
   `profile::switch_profile`, which refuses during a focus, break or keep/discard question and
   closes an Outside-cycle gap first; it returns alerts claimed while closing the old profile
   and launching the new one, for the caller to deliver.
6. Sign-out cleanup uses `profile::finish_sign_out` with a `Cleanup` whose `tokens` deletes the
   account's stored tokens and whose `forget` clears the Calendar adapter's data in the profile
   folder. Call `profile::finish_unfinished_cleanup` at launch before starting any new sign-in.

## Not in this crate

The sync adapter (store, outbox, apply), Clerk sign-in and tokens, Google Calendar, OS
notification delivery and permission APIs, the tray badge image, and the desktop window/tray
shell. `sync_schema` keeps the sync tables and triggers every profile database has, so the sync
adapter works against the same database it did in the Tauri baseline.

## Checks

```sh
cd rune/core
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test
```

Tests run against a fake clock and real SQLite files; nothing touches the network or the OS.
