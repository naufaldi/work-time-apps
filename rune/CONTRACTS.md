# Rune contracts

Short and binding for every crate under `rune/`. Change this file only through the root owner (NAU-420, then the root integration owner NAU-434).

## Crates and owners

| Path           | Crate                                                    | Owner             | Depends on                               |
| -------------- | -------------------------------------------------------- | ----------------- | ---------------------------------------- |
| `rune/`        | `work-time-rune` (lib `work_time_rune`, bin `work-time`) | NAU-420 / NAU-434 | `rune`, `work-time-ui`, `work-time-core` |
| `rune/ui/`     | `work-time-ui` (lib `wt_ui`)                             | NAU-421           | `rune` only                              |
| `rune/core/`   | `work-time-core`                                         | NAU-422           | no `rune`, no UI                         |
| `rune/quota/`  | `work-time-quota`                                        | NAU-31            | no `rune`, no UI, no `work-time-core`    |
| `rune/update/` | `work-time-update`                                       | NAU-903           | no `rune`, no UI, no `work-time-core`    |

The root owns `rune/Cargo.toml`, `rune/Cargo.lock`, `rune/rust-toolchain.toml`, `rune/.gitignore`, `rune/src/lib.rs`, `rune/src/main.rs`, `rune/src/app.rs`, `rune/src/wiring.rs`, `rune/src/engine.rs`, `rune/src/harness.rs`, `rune/src/tests.rs`, `rune/README.md` and this file. Feature crates never edit them; they ask the root owner.

## Building alone, then together

- `rune/` is one Cargo workspace: `members = ["ui", "core", "foreground", "quota", "update", "src/shell"]` plus the root package, one `rune/Cargo.lock`, one `rust-toolchain.toml`. Build and test everything with `cargo test --locked --workspace`, or one crate with `-p work-time-core` / `-p work-time-ui`.
- A new crate (for example the shell at `rune/src/shell/`) may start standalone: its own `[workspace]` table and `Cargo.lock`, the root manifest adding it to `exclude`. Once it lands, the root owner opens one follow-up PR that moves it into `members`, adds the `path` dependency, deletes its sub-lock and `[workspace]` table, and wires it in.
- When folding a crate in, keep the versions its own lock tested (`cargo update -p <crate> --precise <version>`), so the merge changes the graph only where Cargo must.
- Rune line, identical everywhere (same URL and rev, so the lock holds one Rune):
  `rune = { git = "https://github.com/anomalyco/rune", rev = "ee8292efbc2fae95cba793cdda7db67c8221f25f", features = ["woff2"] }`
  `wt_ui` also takes `rune-headless` from the same URL and rev. Without `woff2`, Rune silently drops the app's fonts.
- Toolchain 1.99.1, edition 2024 for every crate except `work-time-core`, which stays on edition 2021 (`rust-version = "1.80"`) as a documented exception. rustfmt therefore applies 2024 style across the workspace and 2021 style in `core`; migrating `work-time-core` is a separate change. Workspace clippy lints live in `rune/Cargo.toml` (`[workspace.lints]`), including `allow_attributes_without_reason` and `undocumented_unsafe_blocks`; `work-time-ui` keeps `unsafe_code = "forbid"` and the same clippy lints in its manifest. Build and test with `--locked`.

## State and events

- One root state, `wiring::AppState`. Screens read it and change it only by `wiring::dispatch(&mut AppState, Event)`. No screen keeps its own copy of the timer, tasks or water totals.
- `Surface` is `Today | Scene | History | Water`, the app's four surfaces.
- A screen is `fn(&AppState, &mut Cx<AppState>) -> El` (`app::ScreenView`), registered in `app::SCREENS`.
- `wt_ui` components stay generic over the state type `S` and take handlers as closures, so they never depend on the root crate.
- Fonts: the root `AppSpec` sets `fonts: wt_ui::typography::FONTS` and `families: wt_ui::typography::FAMILIES`, and the root view calls `wt_ui::Ui::install`. Unstyled text is Figtree; screens pick the other two through `wt_ui::typography`. `work-time --licenses` prints the fonts' OFL text, which must ship with every build.

## The engine

- One owner: the desktop shell's timer service (`rune/src/shell/`, NAU-423) opens the profile, ticks once a second, runs every command through its single apply funnel and delivers alerts (launch alerts included, exactly once) through its alert sink. Nothing else opens a profile, ticks, or touches alerts.
- `launch::assemble` builds the one app: the shell's `TimerService` over the profile, the notifications centre as its alert sink, Calendar, and the accounts service, whose engine access (`EngineGate`) runs through the same timer. `launch::launch()` is what `work-time` runs.
- The window side lives in `rune/src/engine.rs` and `wiring.rs`:
  - `AppState.shell` (`wt_shell::Shell`) holds the one snapshot; `AppState::engine()` reads it as `EngineStatus::{Detached, Opening, Ready(&Snapshot), Failed(&str)}`, and screens read `AppState::snapshot()`. Each publication carries a sequence, so an older one never replaces an answer already shown.
  - A screen asks for a change with `dispatch(s, Event::Engine(Command::Pause))`; `engine::send` hands `command.run(e, now)` to the timer's apply funnel. The answer arrives later as a published snapshot, never synchronously.
  - Answers other than snapshots come back through `engine::Inbox` as `Update::{Rejected, History, Water}` and are drained by the root `poll`. History reads run with `TimerHandle::read`, edits with `apply`. Water requests run with `apply` and `water::execute`, which refuses a request asked for another profile.
  - An idle snapshot whose only change is the clock doesn't redraw; every running phase redraws on each tick.
- `rune/src/harness.rs` is the test rig: the real `assemble` on a temp profile with a test clock and a recorded notification centre. It is never compiled into the app. The `e2e-clock` feature (test only, never in a shipped build) lets the Linux real flow move the clock through `<data dir>/clock-offset-ms`.

## Keys

| Key                           | Where                 | Does                                                                                                                           |
| ----------------------------- | --------------------- | ------------------------------------------------------------------------------------------------------------------------------ |
| `t`                           | Scene                 | Back to Today                                                                                                                  |
| `Esc`                         | Scene, History, Water | Back to Today                                                                                                                  |
| Left/Up, Right/Down, Home/End | switch focused        | Previous / next / first / last surface, wrapping (Rune roving focus group; the switch is one Tab stop on the selected surface) |
| `Space`                       | Scene                 | Scene's primary action (start, pause or resume), as `Event::Engine`                                                            |

Keys with Cmd/Ctrl/Alt held are left to the platform. A focused text field consumes typed letters before the window sees them.

## Element keys

Root keys use the `nav/`, `screen/` and `bar` prefixes. Feature crates prefix theirs with their surface (`today/`, `scene/`, `history/`, `water/`, `mini/`, `limits/`, `updates/`) so keys never collide.

## Proof

Tests drive the real app headless: `rune::App::new(app::spec()).headless_runtime(..)`, then click, focus and key by role and label, and assert what a person sees. Every visible change carries a before/after render.
