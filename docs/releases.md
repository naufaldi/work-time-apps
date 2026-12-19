# Release Work Time for desktop

For a public alpha, build against [production](environments.md). Use staging only for private tests. The [Rune packaging workflow](../.github/workflows/rune-package.yml) produces test artifacts. A successful run doesn't publish a release or prove that sign-in works.

## Build from a reviewed commit

Complete the [hosted checks](deployment.md#verify-before-distribution) with a candidate before publication. For the candidate, supply all four public values to the release build:

| Build variable | Production value |
| --- | --- |
| `WORK_TIME_CLERK_ISSUER` | Clerk Production HTTPS Frontend API URL |
| `WORK_TIME_CLERK_CLIENT_ID` | Public desktop PKCE client ID accepted by the production Worker |
| `WORK_TIME_CLERK_SIGN_UP_URL` | Hosted Account Portal HTTPS `/sign-up` URL for direct registration |
| `WORK_TIME_SYNC_URL` | Production Worker HTTPS origin, without `/v1` |

At `4e28085`, the workflow reads matching GitHub Actions variables for both pull requests and manual runs. Production values are unconfirmed. The planned workflow isolates PR test builds from production settings and validates all four variables on a manual production dispatch. Before dispatch, check that the selected commit implements those safeguards. Compare the values with the approved provider and Worker settings. Reject missing or mixed settings. Don't distribute a PR artifact.

Release builds have no development default. A runtime Clerk override replaces the build-time Clerk group, so test without overrides. Never ship an env file, a staging launcher, a secret or the `e2e-clock` feature.

Run the [repository checks](../AGENTS.md#checks) and the native packaging workflow. Confirm both platform jobs checked out the intended SHA. The underlying build command from `rune/` is:

```sh
cargo build --locked --release -p work-time-rune --bin work-time
```

The command alone doesn't bundle the app. Keep the [platform notices](../packaging/rune/README.md) and check the package contents, signatures and SHA-256 sums against the exact files users will download.

## Test the download

Use clean OS profiles without developer tools or inherited app settings. Test each package you plan to offer:

- Windows x64: double-click `work-time.exe`. For the portable ZIP, extract it fully first.
- Apple Silicon, macOS 13 or later: unzip and double-click `Work Time.app`.

The baseline Windows build is unsigned. The Mac app uses an ad hoc signature and isn't notarized. If the OS blocks launch, record the blocker and hold that package. Don't tell users to bypass security controls. A runner smoke test doesn't verify a downloaded app.

1. Disconnect before first launch. Create a task, start a timer and reopen the app. Check that the task remains without signing in.
2. Reconnect. Choose **Account → Register** and expect **Create your account** without an invitation. Complete Google registration and return to Work Time. Sign out of the app and browser, then use **Sign in** with Google. Confirm the correct account returns without a Calendar grant.
3. Verify [two-profile sync and account isolation](deployment.md#verify-before-distribution) with this build. Record the commit, package hashes, OS versions and results. Hold publication if any required flow fails or remains untested.

## Publish or withdraw

Publish only with release approval. Tag the tested commit, attach the verified files, notices and checksums, and state platform requirements, signing status and known limits. Verify the public downloads against the recorded hashes.

For a bad build, stop offering it and notify users. Changing Actions variables won't change installed copies. Offer a previous verified production build only if it can read the current local profiles and use the current service. Otherwise ship a corrected build after testing. Never ask users to clear app data or switch to staging. For a service incident, follow the [Worker rollback](deployment.md#roll-back-without-losing-work).
