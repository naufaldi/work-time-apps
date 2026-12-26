# Work Time

A desktop focus timer with an honest ledger of what you actually did. Start a 25-minute focus with or without a to-do, take a 5-minute break when you choose to, and see how long each task really took.

A focus earns one Pomodoro only when the timer reaches 25:00. Stop early and you keep the minutes you worked, but not the Pomodoro. No account is needed, and the app works offline.

![Work Time Scene view: an orange illustrated hills backdrop behind a running 24:59 focus timer for the task "Audit flow gamma", with Pause, Finish now (partial) and Today controls and a quick-add bar.](docs/screenshots/scene-running.png)

_Scene: a running focus with the illustrated backdrop and quick-add bar. All screenshots use synthetic example data. The Scene and Today images show those panels before the Activity tab was added; the current app adds an Activity tab between History and Water._

## Try the alpha

The current public build is [v0.1.0-alpha.5](https://github.com/naufaldi/work-time-apps/releases/tag/v0.1.0-alpha.5), a prerelease test build. There is no stable release yet.

- **Windows x64:** [WorkTime-0.1.0-alpha.5-windows-x64-setup.exe](https://github.com/naufaldi/work-time-apps/releases/download/v0.1.0-alpha.5/WorkTime-0.1.0-alpha.5-windows-x64-setup.exe) (recommended per-user setup with Start menu shortcuts) or [WorkTime-0.1.0-alpha.5-windows-x64.exe](https://github.com/naufaldi/work-time-apps/releases/download/v0.1.0-alpha.5/WorkTime-0.1.0-alpha.5-windows-x64.exe) (console-free portable exe)
- **macOS (Apple silicon):** [WorkTime-0.1.0-alpha.5-macos-arm64.dmg](https://github.com/naufaldi/work-time-apps/releases/download/v0.1.0-alpha.5/WorkTime-0.1.0-alpha.5-macos-arm64.dmg), macOS 13 or later
- **Linux x64:** [WorkTime-0.1.0-alpha.5-linux-x64.AppImage](https://github.com/naufaldi/work-time-apps/releases/download/v0.1.0-alpha.5/WorkTime-0.1.0-alpha.5-linux-x64.AppImage), Ubuntu 24.04 x86_64; Activity tracking is X11-only and unsupported on Wayland

Install steps, checksums and the Windows license notices are on the [release page](https://github.com/naufaldi/work-time-apps/releases/tag/v0.1.0-alpha.5): [INSTALL.md](https://github.com/naufaldi/work-time-apps/releases/download/v0.1.0-alpha.5/INSTALL.md), [SHA256SUMS.txt](https://github.com/naufaldi/work-time-apps/releases/download/v0.1.0-alpha.5/SHA256SUMS.txt) and [WorkTime-0.1.0-alpha.5-windows-x64-LICENSES.zip](https://github.com/naufaldi/work-time-apps/releases/download/v0.1.0-alpha.5/WorkTime-0.1.0-alpha.5-windows-x64-LICENSES.zip).

These are early test builds. The Windows setup and exe are unsigned and use the GUI subsystem, so no console window opens; the macOS app is ad-hoc signed and not notarized. SmartScreen or Gatekeeper may block the first launch. If your OS blocks it, don't disable its security controls; build from source or wait for a signed build. See [Code signing policy](#code-signing-policy), [Privacy Policy](PRIVACY.md) and [Release status](#release-status) for signing status, data handling and what is not ready yet.

### Inside the app

![Work Time Today ledger: two open to-dos, Audit flow gamma and Audit flow delta, with partial effort; a completed section with Audit flow alpha and beta marked not started; and the add-to-do bar with an estimate selector.](docs/screenshots/today-ledger.png)

_Today: open to-dos and completed work keep their Pomodoros and partial minutes._

![Work Time Activity tab: tracking off with an Enable tracking button, the main tabs Today, Scene, History, Activity and Water, and the week of 21 to 27 December 2026 with Previous week and Next week controls.](docs/screenshots/activity.png)

_Activity on `main`: now a main tab beside Today, Scene, History and Water. Tracking stays off until you press Enable tracking, and saved weeks remain reachable while tracking is off._

## Code signing policy

Work Time is applying to the [SignPath Foundation](https://signpath.org/) for free code signing of its Windows x64 releases (the standalone/portable executable, the per-user setup installer and the app executable it wraps). Until SignPath approves the project and a signed Windows build passes verification, the current Windows downloads remain unsigned; this section and the release notes will be updated only after that verification.

Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

- **Committers and reviewers:** [@naufaldi](https://github.com/naufaldi), repository owner and maintainer.
- **Approvers:** [@naufaldi](https://github.com/naufaldi); every signing request requires manual approval in SignPath.
- **Privacy policy:** [PRIVACY.md](PRIVACY.md), covering local data, optional account/sync services, update checks and third-party providers.

## What it does

### Focus and breaks

Scene is the timer view. A focus runs for 25:00 and earns one Pomodoro only when it reaches 00:00. Pause and resume with the button or Space when focus is not in a text field or another control. Stopping early records the minutes you actually focused and zero Pomodoros. You can focus without a task.

A break starts only when you press **Start break** and always runs its full 5 minutes. After a focus reaches 00:00, the app waits outside the cycle. It sends one quiet reminder at +5 minutes and shows a badge. Time worked past 00:00 counts only if you add it yourself.

If the computer sleeps or the app crashes during a focus, the countdown freezes and asks whether to keep or discard the time away.

### Today ledger

Today lists open to-dos on ruled-paper rows. Add a to-do with an optional estimate of 1 to 4 Pomodoros, check items off when done, and start a focus from any row or without a task. Each row keeps its effort: full Pomodoros and partial minutes, including time under a minute. Completed work stays visible under Done today and earlier. **Start fresh** archives finished to-dos while keeping their focus time in History.

Scene and Today share the same timer and task. Scene also has a quick-add bar, so you can jot a to-do without leaving the timer.

### History and Activity

History groups finished focus and breaks by local day. A week strip shows each day's total. The daily summary counts Pomodoros, tasks completed and drinks logged, and each card keeps partial focus, extra focus and its category. You can edit a card's category or link the session to a different to-do.

**Activity** is a main tab beside Today, Scene, History and Water. It is optional, local-only tracking and stays off until you press **Enable tracking**. Once on, Work Time samples the foreground app and idle time once a minute, continues while the window is hidden, and stops when you turn it off, quit or switch profiles. Reopening a profile does not restart tracking. Off, empty and paused states explain what is tracked, and week navigation keeps saved weeks reachable while tracking is off. The week view totals active time by app (the default) or category, labels the timeline newest first, and keeps Away, Paused, Ignored and not-tracked minutes separate. You can edit a range or apply an app rule across weeks, ignore an app, or delete a range. Edits to activity never change focus totals or Pomodoros.

### AI limits

Today can optionally show the limits and reset windows that Codex, Claude Code and agy report for themselves. Every tool is off until you switch it on in Today's **AI limits** panel. Codex is read when you switch it on, on **Check now**, and on opening or returning to the window at most every 10 minutes; agy is read when switched on and on **Check now**; Claude Code shares limits through a status-line command you add to its settings. Work Time reads only what these tools report locally, never credential files, keychains or cookies, and never shows or logs what a tool printed. Only Claude's readings are kept, in `claude-limits.json`. A reading older than 30 minutes, past its reset, missing or malformed shows the reason instead of a number. Limits never count as focus time and are never synced or exported.

### Water

Water logs drinks with amounts toward a target you set, with quick logging from the header. Reminders can be off, tied to breaks, on a clock, or both. Drinks appear in the header and in History's daily summary.

### Accounts and sync

Signing in is optional; local work stays offline. With sync configured, the Account panel shows the sync status, when the server last answered (for example `Last synced 30 min ago`, or `No sync confirmed yet` before the first confirmed contact), and a plain timing line: syncs about every 30 seconds while open, retries by itself within about 5 minutes after a failure, and **Sync now** checks immediately. The time moves only after real server contact, survives a restart with that account, and never carries over to another account.

### Desktop behavior

Work Time is one native window built in Rust on Rune. Closing the window hides it to the tray (the menu bar on macOS) while the timer keeps running. The tray shows the clock and timer actions. Desktop notifications follow focus, breaks and water reminders. On compact window sizes, the header wraps into two rows and keeps the live clock visible.

## Privacy and local data

See [PRIVACY.md](PRIVACY.md) for the complete privacy policy, including optional account and sync providers, update checks and deletion. In summary:

Work Time is local-first. The timer, to-do ledger, History, Activity and Water work offline without an account. Each profile is a folder of SQLite files on this computer.

Activity tracking is the only feature that observes other apps, and it stays off until you enable it. It records app names and idle time, with no window titles, keystrokes, screenshots, browser content or URLs. Browser time reads "site unknown" because no browser integration is installed. Activity data lives in its own SQLite file, `work-time.activity.sqlite3`, beside the timer database. It is not part of sync or timer exports and stays on disk until you delete ranges or remove the profile. Like the timer database, it relies on your OS account for local file protection.

AI limits are opt-in per tool and read-only. Work Time opens no credential file, keychain or cookie, never shows or logs what a tool printed, never stores Codex or agy readings, and keeps Claude's percentages or spend, reset times, API wait time and arrival time in `claude-limits.json`. AI limits are never synced or exported and never change the timer or Activity.

The account panel can export your to-dos, focus history, breaks, categories and water logs as JSON or CSV. Exports carry no account identifiers or sign-in details, and activity data is not included.

## Release status

The current public build is v0.1.0-alpha.5. It includes Activity as a main tab with clearer off, empty and paused states and a scrollable weekly ledger; optional AI usage limits on Today for Codex, Claude Code and agy; the Account panel's last-synced time (`Last synced 30 min ago` or `No sync confirmed yet`) with plain-language sync timing; daylight-saving-correct water reminder previews; the notification bell's Windows Do not disturb notice and refresh on return; and a Windows OAuth callback fix so the browser returns cleanly after sign-in. It also includes all seven alpha.4 fixes. `main` matches the alpha.5 app source; later README and documentation changes do not change the app.

The Activity screenshot on this page shows `main`. The Scene and Today screenshots show those panels from alpha.4, before the Activity tab was added. The rest of this README describes `main`.

Still not ready to rely on:

- Clerk sign-in and registration are configured in alpha.5. The Account panel shows when sync last reached the server (`Last synced 30 min ago` or `No sync confirmed yet`), stored per account on this computer and verified against the local test sync service, but live production registration, the Google registration/sign-in callback, token refresh after expiry and authenticated cross-computer task sync have not been verified end to end. A Windows debug build of `ae40c06` completed two browser callbacks with an existing session; the production alpha.5 package itself was not live-signed-in. The timer, to-do ledger, History, Activity and Water work offline without them.
- Google Calendar is not configured in this build and is not ready for general use.
- Activity is optional and local-only: it stays in `work-time.activity.sqlite3` beside the local profile, is not synced or exported, and is implemented for Windows, macOS and Linux X11. Isolated live flows have been exercised on Linux X11 and a Windows standalone build; macOS Activity tracking was not exercised live, voluntary Windows lock/unlock behavior remains unchecked, and Wayland activity tracking is not supported.
- AI limits are opt-in and read-only: packaged checks used stand-in tools and separate real signed-out tools showed signed out. Live readings from signed-in provider accounts, screen-reader speech and a full keyboard pass were not verified. Claude Code requires its status-line command.
- Windows notification wording for Do not disturb was verified on hosted runners; real-profile loudness and Do not disturb playback were not checked.

## Develop

The desktop app is the native Rust build in [`rune/`](rune/README.md), built on [Rune](https://github.com/anomalyco/rune). You need Rust (installed by rustup using the pinned toolchain in [`rune/rust-toolchain.toml`](rune/rust-toolchain.toml)) and the platform packages listed in [`rune/README.md`](rune/README.md#platform-notes).

```sh
cd rune
cargo run --locked                          # run the native desktop app
```

`rune/Cargo.lock` is committed, so pass `--locked`. Release builds use `cargo build --locked --release`. Never ship a build with the test-only `e2e-clock` feature. See [`rune/README.md`](rune/README.md) for headless PNG renders, the Linux real-flow script and platform notes.

The shared sync service and its test fixture run on Bun in [`sync-service/`](sync-service/README.md) and [`e2e/`](e2e/). Contributor standards, fix commands and the review checklist are in [`CONTRIBUTING.md`](CONTRIBUTING.md). From the repository root, run the one non-mutating check:

```sh
bun run check:all   # frozen Bun install, Biome, tsc, Bun tests, rustfmt, Clippy and Cargo tests
```

Bun 1.4.4 (pinned by `packageManager` in `package.json`) and Rust 1.99.1 (pinned in `rune/rust-toolchain.toml`) are the reproducible tool versions. `bun run check:all` includes `cargo test --locked --workspace`, which needs `bun` on `PATH` because the account tests run two devices against the local sync fixture. See [`AGENTS.md`](AGENTS.md#checks) for environment variables, including the test-only `WORK_TIME_TEST_D1=1` run against local workerd/D1. Never add npm, pnpm or yarn lockfiles.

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
