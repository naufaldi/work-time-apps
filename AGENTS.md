# AGENTS.md

## Stack

- Primary desktop app: the native Rust build on Rune in `rune/` (`work-time` binary; build and run docs in `rune/README.md`). It is pinned to the Rune git revision in `rune/Cargo.toml` and the Rust toolchain in `rune/rust-toolchain.toml`; pass `--locked` to Cargo.
- Legacy Tauri 2 app (reference): Rust in `src-tauri/` owns all timer, counting, storage, tray, notification and sign-in state. The renderer is React 19 + TypeScript in `src/`.
- Bun is the only package manager and script runner (`bun.lock`). Never add npm, pnpm or yarn lockfiles.
- UI SDK (`@ui-sdk/react`, `@ui-sdk/core`) is pinned to an exact beta. Screens import the wrappers in `src/ui/`, never `@ui-sdk/*` directly. Don't use its agent bridge or WebMCP.
- Before using UI SDK, read `node_modules/@ui-sdk/react/docs/llms.txt` and the page for the component you need.

## Checks

Primary (Rune):

```sh
cd rune
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
```

To run the Rune real flow on Linux, build with the test-only clock: `cargo build --locked --release --features e2e-clock` (from `rune/`), then `bash e2e/linux-real-flow.sh target/release/work-time <work dir> <screens dir>`. Its test clock reads `<data dir>/clock-offset-ms`. The `e2e-clock` feature is test-only; never enable it in a release build.

Legacy Tauri:

```sh
bun run check   # biome check, tsc --noEmit, bun test, cargo fmt --check, clippy -D warnings, cargo test
```

To run the Tauri real flow on Linux, build with the test-only clock: `bun tauri build --debug --no-bundle --features e2e-clock`. Then run `bun e2e/flow.ts <binary> <data dir> <screens dir>` (and `bun e2e/calendar.ts` with the same arguments for Calendar) under Xvfb with `tauri-driver` and `WebKitWebDriver` installed. `bun e2e/mini.ts` (same arguments) checks the mini window in real windows; it also needs a window manager such as openbox, plus `wmctrl`, `xdotool`, `xprop` and ImageMagick `import`. The `e2e-clock` and `preview` cargo features are test and preview tools. Never enable them in a release build.

## Environment variables

This repository is public. It holds no secrets and no encrypted env file. Every variable below is public or local-only.

| Variable                                                                                                      | Scope                         | Purpose                                                                                                                                         |
| ------------------------------------------------------------------------------------------------------------- | ----------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------- |
| `WORK_TIME_CLERK_ISSUER`                                                                                      | public, runtime or build time | Clerk Frontend API URL (https). Unset means sign-in shows "isn't set up".                                                                       |
| `WORK_TIME_CLERK_CLIENT_ID`                                                                                   | public, runtime or build time | Client id of the Clerk OAuth application (public client, PKCE).                                                                                 |
| `WORK_TIME_CLERK_SIGN_UP_URL`                                                                                 | public, optional              | Hosted sign-up page for Register.                                                                                                               |
| `WORK_TIME_GOOGLE_CLIENT_ID`                                                                                  | public, runtime or build time | App-owned Google OAuth desktop client for the read-only Calendar grant. Unset means Calendar shows "isn't set up".                              |
| `WORK_TIME_GOOGLE_CLIENT_SECRET`                                                                              | local, optional               | Secret Google issues to desktop clients (documented as not confidential). PKCE is used either way. Never commit it.                             |
| `WORK_TIME_GOOGLE_STANDIN_URL`                                                                                | test only, debug builds       | Loopback base URL of a local Google stand-in for the Calendar real-flow check. Ignored in release builds.                                       |
| `WORK_TIME_SYNC_URL`                                                                                          | public, runtime or build time | Sync service base URL (https; loopback http in debug builds only). Unset means sync is off.                                                     |
| `WORK_TIME_DATA_DIR`                                                                                          | local                         | Overrides the app data folder (tests).                                                                                                          |
| `WORK_TIME_E2E_CLOCK_OFFSET_MS`, `WORK_TIME_E2E_FAKE_BROWSER`                                                 | test only, `e2e-clock` builds | Clock offset and scripted browser for the real-flow check.                                                                                      |
| `WORK_TIME_PREVIEW_PORT`, `WORK_TIME_PREVIEW_DB`, `WORK_TIME_PREVIEW_HOST`, `WORK_TIME_PREVIEW_ALLOWED_HOSTS` | local, preview only           | Browser preview bridge and dev server. The DB defaults to a throwaway temp file. Allowed hosts is a comma-separated list for a proxied preview. |

The Clerk secret key never belongs in this app.

The sync service in `sync-service/` (Bun, `bun run sync-service`) reads its own variables. They are set where the service runs, never committed and never given to the desktop app:

| Variable                 | Scope                | Purpose                                                                 |
| ------------------------ | -------------------- | ----------------------------------------------------------------------- |
| `CLERK_SECRET_KEY`       | secret, service only | Verifies each request's Clerk access token through Clerk's Backend API. |
| `CLERK_API_URL`          | public, service only | Clerk Backend API base. Defaults to `https://api.clerk.com/v1`.         |
| `SYNC_DB`                | local, service only  | SQLite file for synced records. Defaults to in-memory (tests only).     |
| `SYNC_HOST`, `SYNC_PORT` | local, service only  | Listen address. Default `127.0.0.1:8787`.                               |

`bun test` covers the service. `cargo test --test sync_flow` runs two devices against it through `e2e/sync-fixture.ts`, so it needs `bun` on the PATH.
