# AGENTS.md

## Stack

- Desktop app: the native Rust build on Rune in `rune/` (`work-time` binary; build and run docs in `rune/README.md`). It is pinned to the Rune git revision in `rune/Cargo.toml` and the Rust toolchain in `rune/rust-toolchain.toml`; pass `--locked` to Cargo.
- Bun hosts the shared sync service and its test fixture in `sync-service/` and `e2e/` (`bun.lock`). Never add npm, pnpm or yarn lockfiles.

## Checks

Contributor standards, fix commands and the review checklist live in [CONTRIBUTING.md](CONTRIBUTING.md). From the repository root, run the one non-mutating check:

```sh
bun run check:all
```

It verifies the frozen Bun lockfile, Biome lint/format (including Markdown), `tsc --noEmit`, Bun sync-service tests, rustfmt, workspace Clippy `-D warnings`, and `cargo test --locked --workspace`. CI runs the same scripts on pull requests: `bun run check:typescript` for TypeScript, config or Markdown changes, `bun run check:rust` for Rune changes, `check:all` for mixed changes, and no-op success when no code check applies. Fix locally with the commands in CONTRIBUTING.md; CI never auto-fixes.

On Capy cloud machines, Setup already prepares the toolchain, Bun packages and Cargo dependencies, and small and medium machines normally start with the workspace tests and Clippy compiled in `rune/target`. Keep that cache warm:

- Run `bun run check:all` as written from the prepared checkout's repository root (`check:rust` runs the Cargo commands from `rune/`). They are the same with or without the cache. If it is missing or older than your branch, Cargo rebuilds what changed; don't skip or shorten a check.
- Don't run `cargo clean`, delete `rune/target`, or change `CARGO_TARGET_DIR`, `CARGO_HOME` or `RUSTFLAGS` as routine steps. A new clone or worktree starts with an empty `target`. If one crate looks stale, use `cargo clean --locked -p <crate>`.
- Don't add `--release` or `--profile real-flow` to these checks. Neither is prebuilt, and neither replaces the default test and Clippy runs.
- A `Cargo.lock`, dependency or toolchain change can recompile most crates and take several minutes.

While CI runs, use your host's pull request notifications where it has them (on Capy, end the turn or wait on the pull request) instead of a shell loop with `sleep`. Without them, use `gh pr checks <number> --watch`.

To run the Rune real flow on Linux, build with the test-only clock: `cargo build --locked --profile real-flow --features e2e-clock` (from `rune/`), then `bash e2e/linux-real-flow.sh target/real-flow/work-time <work dir> <screens dir>`. The `real-flow` profile is only for local real-flow and screenshot iterations; use `--release` for benchmarks, packaging and release-equivalence checks, and never ship or benchmark a `real-flow` build. Its test clock reads `<data dir>/clock-offset-ms`. The `e2e-clock` feature is test-only; never ship an `e2e-clock` build. The same goes for `e2e-update`, used only by `rune/e2e/windows-update.ps1` on a hosted Windows runner.

The scoped scripts behind `check:all` are `bun run check:typescript` (frozen install, Biome, `tsc --noEmit`, Bun tests) and `bun run check:rust` (frozen install, rustfmt, Clippy, workspace Cargo tests). `bun run check` remains the TypeScript-only command used by the deployment guide.

Rune's account tests run two devices against the sync service through `e2e/sync-fixture.ts`, so `cargo test --locked --workspace` needs `bun` on the PATH. Run `bun run check:all` locally before changing `sync-service/` or `e2e/` because TypeScript-only PR checks intentionally skip the expensive Rust workspace tests.

## Environment variables

This repository is public. It holds no secrets and no encrypted env file. Every variable below is public or local-only.

The four Clerk and sync settings form one package configuration. Debug and unconfigured local builds accept runtime settings. In release builds, setting any of the four at compile time locks the group, including blank values for offline test packages. The desktop packaging workflow takes production settings only on explicit manual dispatch from `main`.

| Variable                         | Scope                         | Purpose                                                                                                             |
| -------------------------------- | ----------------------------- | ------------------------------------------------------------------------------------------------------------------- |
| `WORK_TIME_CLERK_ISSUER`         | public, runtime or build time | Clerk Frontend API URL (https). Debug defaults to Work Time development only when no Clerk settings exist.          |
| `WORK_TIME_CLERK_CLIENT_ID`      | public, runtime or build time | Client id of the Clerk OAuth application (public client, PKCE).                                                     |
| `WORK_TIME_CLERK_SIGN_UP_URL`    | public, optional              | Hosted sign-up page for Register.                                                                                   |
| `WORK_TIME_GOOGLE_CLIENT_ID`     | public, runtime or build time | App-owned Google OAuth desktop client for the read-only Calendar grant. Unset means Calendar shows "isn't set up".  |
| `WORK_TIME_GOOGLE_CLIENT_SECRET` | local, optional               | Secret Google issues to desktop clients (documented as not confidential). PKCE is used either way. Never commit it. |
| `WORK_TIME_GOOGLE_STANDIN_URL`   | test only, debug builds       | Loopback base URL of a local Google stand-in for the Calendar real-flow check. Ignored in release builds.           |
| `WORK_TIME_SYNC_URL`             | public, runtime or build time | Sync service base URL (https; loopback http in debug builds only). Unset means sync is off.                         |
| `WORK_TIME_DATA_DIR`             | local                         | Overrides the app data folder (tests).                                                                              |

The Clerk secret key never belongs in this app.

The [sync service](sync-service/README.md) runs on a Cloudflare Worker with the `DB` D1 binding, or locally on Bun (`bun run sync-service`). Both require `WORK_TIME_CLERK_CLIENT_ID` matching the desktop OAuth client and the **server-only** `CLERK_SECRET_KEY`. Only Bun accepts the API URL, SQLite path and listener overrides:

| Variable                 | Scope                | Purpose                                                                 |
| ------------------------ | -------------------- | ----------------------------------------------------------------------- |
| `CLERK_SECRET_KEY`       | secret, service only | Verifies each request's Clerk access token through Clerk's Backend API. |
| `CLERK_API_URL`          | public, service only | Clerk Backend API base. Defaults to `https://api.clerk.com/v1`.         |
| `SYNC_DB`                | local, service only  | SQLite file for synced records. Defaults to in-memory (tests only).     |
| `SYNC_HOST`, `SYNC_PORT` | local, service only  | Listen address. Default `127.0.0.1:8787`.                               |

`bun run test` covers both storage backends. `WORK_TIME_TEST_D1=1` (test only) runs the Rune sync fixture against isolated local workerd/D1 instead of Bun SQLite. Install the frozen Bun dependencies first. No live Clerk or Cloudflare credentials are needed for either fixture.
