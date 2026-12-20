# Work Time native (Rune)

The native Rust build of Work Time, built on [Rune](https://github.com/anomalyco/rune): one native GPU-rendered window.

## Build and run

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
cargo build --locked --release --features e2e-clock   # test-only clock; never ship it
bash e2e/linux-real-flow.sh target/release/work-time <work dir> <screens dir>
```

It checks the tray-driven timer, notifications sent once (a launch alert included, after a crash), the saved Pomodoro and drink across relaunches, quit during a focus, and a refused notification server.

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
| `src/shell/` | `work-time-shell` (`wt_shell`) | The one timer service, tray, mini window, quit and single instance                                                      |
| `core/`      | `work-time-core`               | Timer, to-do ledger and data engine, no shell                                                                           |
| `ui/`        | `work-time-ui` (`wt_ui`)       | Scene & Ledger components and the bundled fonts                                                                         |

One workspace, one `Cargo.lock`. See [CONTRACTS.md](CONTRACTS.md) for ownership and the wiring contract the feature crates plug into.
