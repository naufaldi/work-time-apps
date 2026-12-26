# Work Time native (Rune)

The native Rust build of Work Time, built on [Rune](https://github.com/anomalyco/rune): one native GPU-rendered window.

## Build and run

Contributor standards, fix commands and the review checklist live in
[`CONTRIBUTING.md`](../CONTRIBUTING.md). From the repository root, `bun run check:all` runs every
non-mutating contributor check (including the three Cargo checks below). Direct Cargo commands:

```sh
cd rune
cargo run --locked                    # opens the native window
cargo test --locked --workspace       # root, core and ui tests
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo fmt --all --check
./target/debug/work-time --licenses   # the bundled fonts' licence
```

- `rust-toolchain.toml` pins Rust 1.99.1 (Rune's own toolchain); rustup installs it on first use.
- `Cargo.lock` is committed. Always pass `--locked` so every machine builds the same graph.
- The first build compiles Rune from git and takes about 3 minutes on 4 cores; later builds are incremental.
- Release build: `cargo build --locked --release` (thin LTO). Packaging is NAU-432.

### Headless renders

Every surface renders to PNG without a display:

```sh
./target/debug/work-time --snap today.png --scene today --size 1000x625
```

Scenes: `today`, `scene`, `history`, `water`.

### Linux real flow

The real binary in real windows (Xvfb, openbox, a private session bus with dunst), on fresh data folders:

```sh
cargo build --locked --profile real-flow --features e2e-clock   # test-only clock; never ship it
bash e2e/linux-real-flow.sh target/real-flow/work-time <work dir> <screens dir>
```

The `real-flow` profile is `release` without link-time optimization and with incremental builds, so a small edit rebuilds in seconds instead of about three minutes. The first build takes as long as a release build. Use it only for local real-flow and screenshot iterations. For benchmarks, packaging and release-equivalence checks, build with `--release` and pass `target/release/work-time`.

It checks the tray-driven timer, notifications sent once (a launch alert included, after a crash), the saved Pomodoro and drink across relaunches, quit during a focus, and a refused notification server.

### AI limits

Today can show what Codex, Claude Code and agy report about their own limits. Every tool is off until the person switches it on in Today's AI limits panel; the switches live in `<data dir>/ai-limits.json`. While Claude is off, the status line command reads and prints nothing. Switching a tool off ends a check that is still running. Readings are never stored except Claude's, never synced or exported, and never touch the timer or Activity.

| Tool   | Read-only source                                                | When it is read                                                                      |
| ------ | --------------------------------------------------------------- | ------------------------------------------------------------------------------------ |
| Codex  | `codex app-server`, `account/rateLimits/read`                   | Switched on, Check now, and opening or returning to the window, at most every 10 min |
| Claude | `rate_limits` that Claude Code sends to its status line command | Whenever Claude Code runs `work-time --claude-statusline`, which the person sets up  |
| agy    | `agy usage --json` (agy 1.5.22 or later)                        | Switched on and Check now only; Google asks other apps not to run it on a timer      |

A reading older than 30 minutes, a window past its reset and anything missing or malformed show as unknown with the reason, never as a number. Work Time opens no credential file, keychain or cookie for this and never shows, stores or logs what a tool printed. `claude-limits.json` holds only Claude's percentages or spend, reset times, API wait time and when they arrived. A second idle Claude Code session that repeats an unchanged number can keep that number looking current, because the input doesn't say when it was measured.

### Updates (Windows setup only)

A copy installed by the Windows per-user setup looks for a newer version at launch and every 12 hours, by reading GitHub's public release list. It sends no account, device or usage data; GitHub sees the request's IP address. **Account → Check for updates** looks at once.

- **Channel:** an alpha copy is offered newer alphas and stable releases. A stable copy is offered only stable releases. Drafts, equal or older versions and releases without a Windows setup are never offered.
- **Asking:** nothing downloads until **Download update** and nothing installs until **Restart to update**, which waits while a focus or break is under way. **Later** hides that version for 7 days.
- **Installing:** once the timer agrees to close, no session can start. The app quits, and a checked copy of it in `<data dir>/updates`, made at that click and locked until it starts, runs the setup silently and opens Work Time again. The copy is told only the version; it finds the setup and the installed app itself and refuses to run from anywhere else. If the setup fails, the previous program is put back if it was changed, and the app says so. If even that fails, the copy opens instead and explains how to repair the installation with the setup. App data, settings and account profiles aren't touched.
- **Trust:** a setup runs only with two signatures. The owner's, made offline with minisign, must come from a key compiled into the running app and name this repository, the offered version, the Windows setup and its file name. Windows must accept the other one, including a revocation check and an RFC 3161 timestamp, from a publisher compiled into the app, and the setup's own version details must match. Both are checked after the download and again just before it runs. A publisher's name alone is never enough, because a foundation such as SignPath signs many projects under one name. Release checksums aren't used as proof.
- **Until both exist:** the app compiles in `packaging/rune/windows-trust.json` (publishers, shared with packaging) and `update/owner-keys.json` (owner keys). Both are empty, so release builds name the new version and open its release page, and never install it themselves. A release without the owner's signature file is shown the same way. [Sign Windows updates](../docs/update-signing.md) covers the owner's key.
- **First update:** a build without this feature (alpha.5 and older), or without a publisher and an owner key, needs its next setup downloaded and run by hand once. The setup upgrades it in place.
- **Portable copies** never look for updates or change themselves. macOS and Linux have no updater.

`e2e/windows-update.ps1` runs the whole flow on a hosted Windows runner with throwaway certificates and owner keys, and a build made with `--features e2e-update`. That feature is test-only and packaging refuses it.

### Platform notes

- **Windows:** the MSVC toolchain needs only the Visual Studio C++ build tools. For the GNU toolchain see Rune's README (MinGW binutils on `PATH`). Release builds use the Windows GUI subsystem and open only the Work Time window; debug builds keep the console subsystem and diagnostics. Capture `--licenses` output with redirected stdout (for example `Start-Process ... -RedirectStandardOutput`).
- **macOS:** Xcode command line tools.
- **Linux:** runtime libraries `libxkbcommon0`, `libwayland-client0`, plus `libxkbcommon-x11-0` under X11/Xvfb. Without a Vulkan driver the window falls back to Rune's CPU painter.

## Rune pin

`anomalyco/rune` rev `ee8292efbc2fae95cba793cdda7db67c8221f25f`, the revision OpenCode v2.6.0 ships its native desktop on. Rune is pre-release, so it is pinned by full git revision. Every crate in this tree must use the same URL and rev, or Cargo builds two copies of Rune. Bumping it is its own change: read the new rev's `Cargo.toml`, update every Rune line, run the full check above.

## Layout

| Path         | Crate                          | What                                                                                                                    |
| ------------ | ------------------------------ | ----------------------------------------------------------------------------------------------------------------------- |
| `src/`       | `work-time-rune`               | The joined app: window, surfaces (Today, Scene, History, Water), Calendar, notifications, accounts, and the root wiring |
| `quota/`     | `work-time-quota`              | AI limits: reads what Codex, Claude Code and agy report, with no UI                                                     |
| `update/`    | `work-time-update`             | Windows updates: finds, downloads, verifies and installs newer versions, with no UI                                     |
| `src/shell/` | `work-time-shell` (`wt_shell`) | The one timer service, tray, mini window, quit and single instance                                                      |
| `core/`      | `work-time-core`               | Timer, to-do ledger and data engine, no shell                                                                           |
| `ui/`        | `work-time-ui` (`wt_ui`)       | Scene & Ledger components and the bundled fonts                                                                         |

One workspace, one `Cargo.lock`. See [CONTRACTS.md](CONTRACTS.md) for ownership and the wiring contract the feature crates plug into.
