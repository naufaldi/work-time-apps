# work-time-apps

Work Time is a desktop focus timer for Mac and Windows, with an honest task ledger. Start a 25-minute focus with or without a to-do, take the 5-minute break when you choose to, and see how much effort each task really took.

**Status:** Phase 1 is in progress. The timer, the Today ledger, the Scene and Clerk-hosted sign-in work locally. Sync between computers, history, Google Calendar and water reminders aren't built yet.

## What works today

- **Timer rules.** A focus counts as one Pomodoro only when its 25:00 runs out, and only once. Stopping at 18 minutes records 18 partial minutes and no Pomodoro. After 0:00 the app waits outside the cycle: it sends one quiet reminder at +5 minutes and then shows a badge. A break starts only when you press Start break, and always lasts the full 5 minutes. Time worked past 0:00 counts only if you add it yourself.
- **Today and Scene.** Today is the to-do ledger and Scene is the timer view. Both show the same timer, and you can switch between them or add to-dos without touching the deadline.
- **Task effort.** Each task shows how many Pomodoros and minutes it took, including partial minutes, and keeps showing them after you check it off.
- **Recovery.** If the computer sleeps or the app crashes during a focus, the countdown freezes and the app asks whether to keep or discard the time away.
- **Desktop.** Closing the window hides it to the tray (or menubar) and the timer keeps running. The tray menu and notifications follow the timer.
- **Accounts.** Optional sign-in and registration open Clerk's hosted page in the system browser. Each account has its own local profile on the computer.

## Develop

The default desktop app is the native Rust build in [`rune/`](rune/README.md), built on [Rune](https://github.com/anomalyco/rune). You need Rust (the pinned toolchain in `rune/rust-toolchain.toml`, installed by rustup on first use) and the platform packages listed in [`rune/README.md`](rune/README.md#platform-notes).

```sh
cd rune
cargo run --locked                          # run the native desktop app
cargo test --locked --workspace             # root, core and ui tests
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo fmt --all --check
```

`rune/Cargo.lock` is committed, so pass `--locked`. Release builds use `cargo build --locked --release`. Never ship a build with the test-only `e2e-clock` feature. See [`rune/README.md`](rune/README.md) for headless renders and the Linux real flow.

### Legacy Tauri app

The Tauri 2 app in `src/` and `src-tauri/` stays available explicitly as reference. You need [Bun](https://bun.sh), Rust (stable), and the [Tauri 2 prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS.

```sh
bun install --frozen-lockfile
bun tauri dev            # run the Tauri desktop app
bun run check            # Biome lint, TypeScript, Bun tests, rustfmt, Clippy and cargo tests
```

To see the legacy UI in a browser without the desktop shell, run `bun run preview:bridge` in one terminal and `bun run preview:ui` in another. This browser preview runs the real timer engine behind a local HTTP bridge. It has no tray, notifications or sign-in.

## Sign-in configuration (public values only)

Sign-in is off until a Clerk instance exists. The app reads three **public** values, either from the environment at runtime or baked in at build time:

| Variable                      | What it is                                                                          |
| ----------------------------- | ----------------------------------------------------------------------------------- |
| `WORK_TIME_CLERK_ISSUER`      | The Clerk Frontend API URL, e.g. `https://your-app.clerk.accounts.dev`              |
| `WORK_TIME_CLERK_CLIENT_ID`   | The client id of a Clerk OAuth application of the **public** type (PKCE, no secret) |
| `WORK_TIME_CLERK_SIGN_UP_URL` | Optional. The hosted Account Portal sign-up page, used by Register                  |

Never put a Clerk secret key in this app or this repository. The desktop app is a public client.

## License

[Apache License 2.0](LICENSE). The bundled fonts are under the SIL Open Font License; see [src/fonts/README.md](src/fonts/README.md).
