# Work Time

A desktop focus timer with an honest ledger of what you actually did. Start a 25-minute focus with or without a to-do, take a 5-minute break when you choose to, and see how long each task really took.

A focus earns one Pomodoro only when the timer reaches 25:00. Stop early and you keep the minutes you worked, but not the Pomodoro. No account is needed, and the app works offline.

![Work Time Scene view: an orange illustrated hills backdrop behind a running 24:59 focus timer for the task "Audit flow gamma", with Pause, Finish now (partial) and Today controls and a quick-add bar.](docs/screenshots/scene-running.png)

_Scene on `main`: a running focus with the illustrated backdrop and quick-add bar. All screenshots use synthetic example data._

## Try the alpha

The current public build is [v0.1.0-alpha.4](https://github.com/naufaldi/work-time-apps/releases/tag/v0.1.0-alpha.4), a prerelease test build. There is no stable release yet.

- **Windows x64:** [WorkTime-0.1.0-alpha.4-windows-x64-setup.exe](https://github.com/naufaldi/work-time-apps/releases/download/v0.1.0-alpha.4/WorkTime-0.1.0-alpha.4-windows-x64-setup.exe) (recommended per-user setup with Start menu shortcuts) or [WorkTime-0.1.0-alpha.4-windows-x64.exe](https://github.com/naufaldi/work-time-apps/releases/download/v0.1.0-alpha.4/WorkTime-0.1.0-alpha.4-windows-x64.exe) (console-free portable exe)
- **macOS (Apple silicon):** [WorkTime-0.1.0-alpha.4-macos-arm64.dmg](https://github.com/naufaldi/work-time-apps/releases/download/v0.1.0-alpha.4/WorkTime-0.1.0-alpha.4-macos-arm64.dmg), macOS 13 or later
- **Linux x64:** [WorkTime-0.1.0-alpha.4-linux-x64.AppImage](https://github.com/naufaldi/work-time-apps/releases/download/v0.1.0-alpha.4/WorkTime-0.1.0-alpha.4-linux-x64.AppImage), Ubuntu 24.04 x86_64; weekly activity is X11-only and unsupported on Wayland

Install steps, checksums and the Windows license notices are on the [release page](https://github.com/naufaldi/work-time-apps/releases/tag/v0.1.0-alpha.4): [INSTALL.md](https://github.com/naufaldi/work-time-apps/releases/download/v0.1.0-alpha.4/INSTALL.md), [SHA256SUMS.txt](https://github.com/naufaldi/work-time-apps/releases/download/v0.1.0-alpha.4/SHA256SUMS.txt) and [WorkTime-0.1.0-alpha.4-windows-x64-LICENSES.zip](https://github.com/naufaldi/work-time-apps/releases/download/v0.1.0-alpha.4/WorkTime-0.1.0-alpha.4-windows-x64-LICENSES.zip).

These are early test builds. The Windows setup and exe are unsigned and use the GUI subsystem, so no console window opens; the macOS app is ad-hoc signed and not notarized. SmartScreen or Gatekeeper may block the first launch. If your OS blocks it, don't disable its security controls; build from source or wait for a signed build. See [Release status](#release-status) for what is not ready yet.

### Inside the app

![Work Time Today ledger: two open to-dos, Audit flow gamma and Audit flow delta, with partial effort; a completed section with Audit flow alpha and beta marked not started; and the add-to-do bar with an estimate selector.](docs/screenshots/today-ledger.png)

_Today on `main`: open to-dos and completed work keep their Pomodoros and partial minutes._

![Work Time Weekly activity: tracking off with an Enable tracking button, 3 min active for work-time under Work, 2 min focus, 0 Pomodoros, and the week of 21 to 27 December 2026.](docs/screenshots/weekly-activity.png)

_History → Weekly activity: unchanged from alpha.3, and tracking stays off until you press Enable tracking._

## What it does

### Focus and breaks

Scene is the timer view. A focus runs for 25:00 and earns one Pomodoro only when it reaches 00:00. Pause and resume with the button or Space when focus is not in a text field or another control. Stopping early records the minutes you actually focused and zero Pomodoros. You can focus without a task.

A break starts only when you press **Start break** and always runs its full 5 minutes. After a focus reaches 00:00, the app waits outside the cycle. It sends one quiet reminder at +5 minutes and shows a badge. Time worked past 00:00 counts only if you add it yourself.

If the computer sleeps or the app crashes during a focus, the countdown freezes and asks whether to keep or discard the time away.

### Today ledger

Today lists open to-dos on ruled-paper rows. Add a to-do with an optional estimate of 1 to 4 Pomodoros, check items off when done, and start a focus from any row or without a task. Each row keeps its effort: full Pomodoros and partial minutes, including time under a minute. Completed work stays visible under Done today and earlier. **Start fresh** archives finished to-dos while keeping their focus time in History.

Scene and Today share the same timer and task. Scene also has a quick-add bar, so you can jot a to-do without leaving the timer.

### History and weekly activity

History groups finished focus and breaks by local day. A week strip shows each day's total. The daily summary counts Pomodoros, tasks completed and drinks logged, and each card keeps partial focus, extra focus and its category. You can edit a card's category or link the session to a different to-do.

**History → Weekly activity** is optional, local-only tracking. It is off until you press **Enable tracking**. Once on, Work Time samples the foreground app and idle time once a minute, continues while the window is hidden, and stops when you turn it off, quit or switch profiles. Reopening a profile does not restart tracking. The week view totals active time by app or category and keeps Away, Paused, Ignored and not-tracked minutes separate. You can edit a range or apply an app rule across weeks, ignore an app, or delete a range. Edits to activity never change focus totals or Pomodoros.

### Water

Water logs drinks with amounts toward a target you set, with quick logging from the header. Reminders can be off, tied to breaks, on a clock, or both. Drinks appear in the header and in History's daily summary.

### Desktop behavior

Work Time is one native window built in Rust on Rune. Closing the window hides it to the tray (the menu bar on macOS) while the timer keeps running. The tray shows the clock and timer actions. Desktop notifications follow focus, breaks and water reminders. On compact window sizes, the header wraps into two rows and keeps the live clock visible.

## Privacy and local data

Work Time is local-first. The timer, to-do ledger, History, Water and weekly activity work offline without an account. Each profile is a folder of SQLite files on this computer.

Weekly activity is the only feature that observes other apps, and it stays off until you enable it. It records app names and idle time, with no window titles, keystrokes, screenshots, browser content or URLs. Browser time reads "site unknown" because no browser integration is installed. Activity data lives in its own SQLite file, `work-time.activity.sqlite3`, beside the timer database. It is not part of sync or timer exports and stays on disk until you delete ranges or remove the profile. Like the timer database, it relies on your OS account for local file protection.

The account panel can export your to-dos, focus history, breaks, categories and water logs as JSON or CSV. Exports carry no account identifiers or sign-in details, and activity data is not included.

## Release status

The current public build is v0.1.0-alpha.4. It includes the seven alpha.4 fixes: Space pause and resume, sub-minute Today effort, a Scene-only `T` hint, `Finish now (partial)` in Scene, the compact-header live timer, Today's "Nothing left open" headline and History's focus empty-state wording. It also adds console-free Windows release builds and the optional per-user Windows setup. `main` matches the alpha.4 app source; later README and documentation changes do not change the app.

The Scene and Today screenshots on this page show `main`, identical to the alpha.4 app source. Weekly activity is unchanged from alpha.3. The rest of this README describes `main`.

Still not ready to rely on:

- Clerk sign-in and registration are configured in alpha.4, but live account sign-in, the Google registration/sign-in callback, token refresh and authenticated cross-computer task sync have not been verified end to end. The timer, to-do ledger, History, Water and weekly activity work offline without them.
- Google Calendar is not configured in this build and is not ready for general use.
- Weekly activity is optional and local-only: it stays in `work-time.activity.sqlite3` beside the local profile, is not synced or exported, and is implemented for Windows, macOS and Linux X11. Only the Linux X11 flow has been exercised live; Wayland activity tracking is not supported.

## Develop

The desktop app is the native Rust build in [`rune/`](rune/README.md), built on [Rune](https://github.com/anomalyco/rune). You need Rust (installed by rustup using the pinned toolchain in [`rune/rust-toolchain.toml`](rune/rust-toolchain.toml)) and the platform packages listed in [`rune/README.md`](rune/README.md#platform-notes).

```sh
cd rune
cargo run --locked                          # run the native desktop app
cargo test --locked --workspace             # root, core and ui tests
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo fmt --all --check
```

`rune/Cargo.lock` is committed, so pass `--locked`. Release builds use `cargo build --locked --release`. Never ship a build with the test-only `e2e-clock` feature. See [`rune/README.md`](rune/README.md) for headless PNG renders, the Linux real-flow script and platform notes. `cargo test --locked --workspace` needs `bun` on `PATH` because the account tests run two devices against the local sync fixture.

The shared sync service and its test fixture run on Bun in [`sync-service/`](sync-service/README.md) and [`e2e/`](e2e/). From the repository root:

```sh
bun install --frozen-lockfile
bun run check   # Biome, tsc --noEmit and Bun tests
```

See [`AGENTS.md`](AGENTS.md#checks) for the full check list and environment variables, including the test-only `WORK_TIME_TEST_D1=1` run against local workerd/D1. Never add npm, pnpm or yarn lockfiles.

## Local sign-in and sync settings

Everything local works without an account. Open **Sign in** in the header and choose **Register** or **Sign in** to use Clerk's hosted page in the system browser; Work Time never asks for your password. In a debug build without Clerk settings, that page uses Work Time's development instance, so use test identities only. Google sign-in there requests basic identity, not Calendar access.

Set public values at runtime or build time when configuring your own local build. Set the Clerk issuer and client ID together. Any runtime Clerk setting replaces the entire build-time group, and a blank issuer disables sign-in. Changing issuers, or upgrading from a saved session without an issuer, requires signing in again. Local work is retained.

| Variable                      | What it is                                                                  |
| ----------------------------- | --------------------------------------------------------------------------- |
| `WORK_TIME_CLERK_ISSUER`      | Clerk Frontend API HTTPS URL, e.g. `https://your-app.clerk.accounts.dev`    |
| `WORK_TIME_CLERK_CLIENT_ID`   | Client ID of a public Clerk OAuth application (PKCE, no secret)             |
| `WORK_TIME_CLERK_SIGN_UP_URL` | Optional hosted Account Portal sign-up page, used by Register               |
| `WORK_TIME_SYNC_URL`          | Optional HTTPS base URL of a matching sync service; unset means sync is off |

Register `http://127.0.0.1/callback` for the public client with PKCE required. Work Time picks an available loopback port and requests `openid email profile`. For direct registration, use the hosted Account Portal `/sign-up` URL with its default `/oauth-consent` page on the same origin. If you host consent elsewhere, omit `WORK_TIME_CLERK_SIGN_UP_URL` and choose **Sign up** on Clerk's sign-in page.

Release packages take production values only through a manual production dispatch from `main` in the desktop packaging workflows. The workflows do not read repository variables. Never put a Clerk secret key in this app or this repository. See [`AGENTS.md`](AGENTS.md#environment-variables) for the full variable list, including Calendar settings and the sync service's server-only variables, and [`docs/environments.md`](docs/environments.md), [`docs/releases.md`](docs/releases.md) and [`docs/deployment.md`](docs/deployment.md) for environment boundaries, packaging and deployment.

## License

[Apache License 2.0](LICENSE). The bundled fonts are under the SIL Open Font License; see [`rune/ui/assets/fonts/README.md`](rune/ui/assets/fonts/README.md) and [`OFL.txt`](rune/ui/assets/fonts/OFL.txt).
