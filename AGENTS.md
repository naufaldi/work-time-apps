# AGENTS.md

## Stack

- Tauri 2 desktop app for macOS and Windows. Rust in `src-tauri/` owns all timer, counting, storage, tray, notification and sign-in state. The renderer is React 19 + TypeScript in `src/`.
- Bun is the only package manager and script runner (`bun.lock`). Never add npm, pnpm or yarn lockfiles.
- UI SDK (`@ui-sdk/react`, `@ui-sdk/core`) is pinned to an exact beta. Screens import the wrappers in `src/ui/`, never `@ui-sdk/*` directly. Don't use its agent bridge or WebMCP.
- Before using UI SDK, read `node_modules/@ui-sdk/react/docs/llms.txt` and the page for the component you need.

## Checks

```sh
bun run check   # biome check, tsc --noEmit, bun test, cargo fmt --check, clippy -D warnings, cargo test
```

To run the real flow on Linux, build with the test-only clock: `bun tauri build --debug --no-bundle --features e2e-clock`. Then run `bun e2e/flow.ts <binary> <data dir> <screens dir>` under Xvfb with `tauri-driver` and `WebKitWebDriver` installed. The `e2e-clock` and `preview` cargo features are test and preview tools. Never enable them in a release build.

## Environment variables

This repository is public. It holds no secrets and no encrypted env file. Every variable below is public or local-only.

| Variable                                                                                                      | Scope                         | Purpose                                                                                                                                         |
| ------------------------------------------------------------------------------------------------------------- | ----------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------- |
| `WORK_TIME_CLERK_ISSUER`                                                                                      | public, runtime or build time | Clerk Frontend API URL (https). Unset means sign-in shows "isn't set up".                                                                       |
| `WORK_TIME_CLERK_CLIENT_ID`                                                                                   | public, runtime or build time | Client id of the Clerk OAuth application (public client, PKCE).                                                                                 |
| `WORK_TIME_CLERK_SIGN_UP_URL`                                                                                 | public, optional              | Hosted sign-up page for Register.                                                                                                               |
| `WORK_TIME_DATA_DIR`                                                                                          | local                         | Overrides the app data folder (tests).                                                                                                          |
| `WORK_TIME_E2E_CLOCK_OFFSET_MS`, `WORK_TIME_E2E_FAKE_BROWSER`                                                 | test only, `e2e-clock` builds | Clock offset and scripted browser for the real-flow check.                                                                                      |
| `WORK_TIME_PREVIEW_PORT`, `WORK_TIME_PREVIEW_DB`, `WORK_TIME_PREVIEW_HOST`, `WORK_TIME_PREVIEW_ALLOWED_HOSTS` | local, preview only           | Browser preview bridge and dev server. The DB defaults to a throwaway temp file. Allowed hosts is a comma-separated list for a proxied preview. |

The Clerk secret key never belongs in this app.
