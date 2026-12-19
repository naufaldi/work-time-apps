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

The shared sync service in `sync-service/` and its test fixture run on Bun. See [`AGENTS.md`](AGENTS.md) for the sync-service checks and environment variables.

## Sign-in configuration (public values only)

In a debug build, open **Account → Sign in** or **Register** to use Work Time's Clerk development instance. Use test identities only. Google sign-in there requests basic identity, not Calendar access. You can also keep working without an account.

Release builds have no development default. Set the public values below when building or running the app. The Windows and macOS packaging workflow reads matching GitHub Actions **variables**, not secrets. Set the issuer and client ID together: any runtime Clerk setting replaces the entire build-time group. A blank issuer disables sign-in. Changing issuers or upgrading from a saved session without an issuer requires signing in again; local work is retained.

| Variable                      | What it is                                                                          |
| ----------------------------- | ----------------------------------------------------------------------------------- |
| `WORK_TIME_CLERK_ISSUER`      | The Clerk Frontend API URL, e.g. `https://your-app.clerk.accounts.dev`              |
| `WORK_TIME_CLERK_CLIENT_ID`   | The client id of a Clerk OAuth application of the **public** type (PKCE, no secret) |
| `WORK_TIME_CLERK_SIGN_UP_URL` | Optional. The hosted Account Portal sign-up page, used by Register                  |
| `WORK_TIME_SYNC_URL`          | Optional HTTPS base URL of the matching sync service. Without it, work stays local. |

Register `http://127.0.0.1/callback` for the public client with PKCE required. The app selects an available loopback port and requests `openid email profile`. For direct registration, use the hosted Account Portal `/sign-up` URL with its default `/oauth-consent` page on the same origin. If you host consent elsewhere, omit the sign-up URL and choose **Sign up** on Clerk's sign-in page. Never put a Clerk secret key in this app or this repository.

## License

[Apache License 2.0](LICENSE). The bundled fonts are under the SIL Open Font License; see [rune/ui/assets/fonts/README.md](rune/ui/assets/fonts/README.md) and [`OFL.txt`](rune/ui/assets/fonts/OFL.txt).
