# Rune rewrite contracts

Short and binding for every crate under `rune/`. Change this file only through the root owner (NAU-420).

## Crates and owners

| Path | Crate | Owner | Depends on |
| --- | --- | --- | --- |
| `rune/` | `work-time-rune` (bin `work-time`) | NAU-420 | `rune` |
| `rune/ui/` | `work-time-ui` (lib `wt_ui`) | NAU-421 | `rune` only |
| `rune/core/` | `work-time-core` | NAU-422 | no `rune`, no UI |

The root owns `rune/Cargo.toml`, `rune/Cargo.lock`, `rune/rust-toolchain.toml`, `rune/.gitignore`, `rune/src/main.rs`, `rune/src/app.rs`, `rune/src/wiring.rs`, `rune/README.md` and this file. Feature crates never edit them; they ask the root owner.

## Building alone, then together

- The root manifest is the workspace root with `exclude = ["ui", "core"]` (and no `members` list), so the root builds on its own and `rune/ui` and `rune/core` each resolve as their own workspace with their own `Cargo.lock` until they land; an empty `[workspace]` table in a sibling manifest is optional.
- After a feature crate lands on `rewrite/rune`, the root owner opens one follow-up PR that moves it into `members`, adds the `path` dependency, deletes its sub-lock and any `[workspace]` table, and wires it into `app.rs`.
- Rune line, identical everywhere:
  `rune = { git = "https://github.com/anomalyco/rune", rev = "ee8292efbc2fae95cba793cdda7db67c8221f25f" }`
- Toolchain 1.99.1, edition 2024, `cargo clippy -D warnings`, `cargo fmt`. Build and test with `--locked`.

## State and events

- One root state, `wiring::AppState`. Screens read it and change it only by `wiring::dispatch(&mut AppState, Event)`. No screen keeps its own copy of the timer, tasks or water totals.
- `Surface` is `Today | Scene | History | Water`, the same four as the Tauri app's surface switch.
- A screen is `fn(&AppState, &mut Cx<AppState>) -> El` (`app::ScreenView`), registered in `app::SCREENS`.
- `wt_ui` components stay generic over the state type `S` and take handlers as closures, so they never depend on the root crate.
- `work-time-core` exposes the engine as typed Rust calls and a snapshot value. The core wiring follow-up adds the snapshot to `AppState`, timer commands to `Event`, and drives ticks from `AppSpec::poll`. Blocking I/O runs off the UI thread (`rune::task`), never inside a view.

## Keys (from main's App.tsx)

| Key | Where | Does |
| --- | --- | --- |
| `t` | Scene | Back to Today |
| `Esc` | Scene, History, Water | Back to Today |
| Left/Up, Right/Down, Home/End | switch focused | Previous / next / first / last surface, wrapping (Rune roving focus group; the switch is one Tab stop on the selected surface) |
| `Space` | Scene | Start, pause or resume (reserved for the core wiring follow-up) |

Keys with Cmd/Ctrl/Alt held are left to the platform. A focused text field consumes typed letters before the window sees them.

## Element keys

Root keys use the `nav/`, `screen/` and `bar` prefixes. Feature crates prefix theirs with their surface (`today/`, `scene/`, `history/`, `water/`, `mini/`) so keys never collide.

## Proof

Tests drive the real app headless: `rune::App::new(app::spec()).headless_runtime(..)`, then click, focus and key by role and label, and assert what a person sees. Every visible change carries a before/after render.
