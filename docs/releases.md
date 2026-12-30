# Release Work Time for desktop

For a public alpha, build against [production](environments.md). Use staging only for private tests. The [Rune packaging workflow](../.github/workflows/rune-package.yml) is the single desktop packaging workflow: it builds offline test packages by default, and a manual production run from `main` builds the production Windows per-user setup and standalone exe, macOS drag-to-Applications DMG and Linux AppImage in parallel and assembles them with checksums and install notes. A successful run doesn't publish a release or prove that sign-in works.

## Build from a reviewed commit

Complete the [hosted checks](deployment.md#verify-before-distribution) with a candidate before publication. For the candidate, supply all four public values to the release build:

| Build variable                | Production value                                                   |
| ----------------------------- | ------------------------------------------------------------------ |
| `WORK_TIME_CLERK_ISSUER`      | Clerk Production HTTPS Frontend API URL                            |
| `WORK_TIME_CLERK_CLIENT_ID`   | Public desktop PKCE client ID accepted by the production Worker    |
| `WORK_TIME_CLERK_SIGN_UP_URL` | Hosted Account Portal HTTPS `/sign-up` URL for direct registration |
| `WORK_TIME_SYNC_URL`          | Production Worker HTTPS origin, without `/v1`                      |

1. Confirm the four public values in the packaging workflow with the production Clerk and Worker owners. Use HTTPS origins without a trailing slash for issuer and sync. The workflow doesn't read repository variables.
2. Pin the [reviewed fingerprint](../packaging/rune/README.md) in `packaging/rune/build.py` once per configuration. The production build stops if the pin is missing, any value changes, or a packaged binary contains a staging, development, secret, preview or test-clock marker.
3. Run the [repository checks](../AGENTS.md#checks). In GitHub Actions, select **Rune desktop packages → Run workflow**, choose `main`, check **production**, and set `release_version` (for example `0.1.0-alpha.6`). The macOS job also opens the packaged app and upgrades a profile from the previous release; inspect its `rune-macos-arm64-window-production` screenshots. Confirm the Linux, Windows portable, Windows setup and macOS jobs checked out the intended SHA. Only use artifacts ending in `-production` or `work-time-release-assets` as candidates.

Packaged apps ignore runtime Clerk and sync overrides, even on computers previously used for staging. PR builds and manual test builds have these settings locked off. Debug builds and local builds without compiled settings still accept runtime overrides. Never ship an env file, a staging launcher, a secret or the `e2e-clock` feature.

The underlying build command from `rune/` is:

```sh
cargo build --locked --release -p work-time-rune --bin work-time
```

On Windows, release builds use the GUI subsystem (`work-time.exe` PE subsystem `windows-gui`, 2) so opening Work Time shows only its desktop window and never a console or terminal. Debug builds (`cargo run` or `cargo build` without `--release`) keep the console subsystem and its diagnostics. A release executable launched without inherited standard handles routes missing stdout/stderr to `NUL` so Rune's startup diagnostics do not panic, while redirected output (such as `--licenses` capture) still works. The packaging build and workflow check the PE subsystem and exercise an isolated no-handle launch on Windows.

The command alone doesn't check the pin or bundle the app. Keep the [platform notices](../packaging/rune/README.md) and check the package contents, signatures and SHA-256 sums against the exact files users will download.

## Test the download

Use clean OS profiles without developer tools or inherited app settings. Test each package you plan to offer:

- Windows x64: download `WorkTime-<version>-windows-x64-setup.exe` (recommended per-user setup with Start menu shortcuts) and run it, or download `WorkTime-<version>-windows-x64.exe` and run it directly as the portable standalone exe. Extract `WorkTime-<version>-windows-x64-LICENSES.zip` beside the portable exe as `LICENSES\` for the companion notices; the setup installs them beside the app.
- Apple Silicon, macOS 13 or later: open `WorkTime-<version>-macos-arm64.dmg`, drag `Work Time.app` to Applications and open it from Applications.
- Linux x64: download `WorkTime-<version>-linux-x64.AppImage`, make it executable and run it. Check the [runtime libraries](../rune/README.md) on the target distribution.

The baseline Windows build is unsigned. The Mac app uses an ad hoc signature and isn't notarized. If the OS blocks launch, record the blocker and hold that package. Don't tell users to bypass security controls. A runner smoke test doesn't verify a downloaded app.

1. Disconnect before first launch. Create a task, start a timer and reopen the app. Check that the task remains without signing in.
2. Reconnect. Choose **Account → Register** and expect **Create your account** without an invitation. Complete Google registration and return to Work Time. Sign out of the app and browser, then use **Sign in** with Google. Confirm the correct account returns without a Calendar grant.
3. Verify [two-profile sync and account isolation](deployment.md#verify-before-distribution) with this build. Record the commit, package hashes, OS versions and results. Hold publication if any required flow fails or remains untested.

## Offer the release as an update

Installed Windows copies with the [updater](../rune/README.md#updates-windows-setup-only) see a release as soon as it is public with its Windows setup attached. They can install it only when a publisher and an owner key their build names have both signed the setup, and the owner's `.minisig` file is attached beside it. Otherwise they link to the release page. Follow [Sign Windows updates](update-signing.md) after Windows signing and before publishing. Say in the release notes that alpha.5 and older need one manual setup.

Withdrawing a release or marking it as a draft stops new offers. It doesn't change copies that already updated, and the app never installs an older version over a newer one.

## Publish or withdraw

Publish only with release approval. Tag the tested commit, attach the verified files, notices, install notes and checksums, and state platform requirements, signing status and known limits. Verify the public downloads against the recorded hashes. Don't change or replace an existing release's assets.

For a bad build, stop offering it and notify users. Changing the workflow won't change installed copies. Offer a previous verified production build only if it can read the current local profiles and use the current service. Otherwise ship a corrected build after testing. Never ask users to clear app data or switch to staging. For a service incident, follow the [Worker rollback](deployment.md#roll-back-without-losing-work).
