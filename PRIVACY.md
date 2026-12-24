# Work Time Privacy Policy

Effective 2026-12-24. Work Time is an open-source desktop focus timer and task ledger for Windows, macOS and Linux, published at [naufaldi/work-time-apps](https://github.com/naufaldi/work-time-apps). Questions and reports can be opened in the [public issue tracker](https://github.com/naufaldi/work-time-apps/issues) without including sensitive personal information.

Work Time is local-first. The timer, task ledger, History, Activity, Water and imports/exports work offline without an account. No analytics, advertising, crash reporting or usage telemetry is built in.

## Local data

Work Time stores each profile in a folder under your operating system's application data location. The profile contains your tasks, focus and break history, categories, water logs, settings and any account session tied to that local profile. Activity data, when enabled, is stored in a separate local SQLite file beside the profile (`work-time.activity.sqlite3`). Exports you request from the Account panel contain tasks, focus history, breaks, categories and water logs as JSON or CSV; they do not contain account identifiers or sign-in details, and Activity data is not included. Uninstalling the Windows setup preserves app data unless you remove the data folder yourself; you remain responsible for any backups or exports you keep.

### Activity

Activity tracking is optional, local-only and off until you enable it. When enabled, Work Time samples the foreground application name and idle time about once a minute, including while its window is hidden, until you turn tracking off, quit or switch profiles. It does not record window titles, keystrokes, screenshots, browser content or URLs; browser time is recorded as "site unknown" because no browser integration is installed. Activity data is never synced or exported, and you can edit ranges, ignore apps or delete ranges in the app.

### AI limits

AI limits are optional and off per tool until you enable them. Work Time reads only what Codex, Claude Code and agy report locally about their own limits; it never reads credential files, keychains or cookies, never shows or logs what a tool printed, and never stores Codex or agy readings. It keeps only Claude's percentages or spend, reset times, API wait time and arrival time in a local `claude-limits.json` file. AI limits are never synced or exported and never affect your timer or Activity data.

## When Work Time uses the network

- **Update checks (installed Windows setup):** A copy installed by the per-user Windows setup reads GitHub's public release list at launch and about every 12 hours, and when you choose **Account → Check for updates**. Work Time sends no account, device or usage data; GitHub receives the request's IP address and normal request metadata. Nothing downloads until you choose **Download update**, and nothing installs until you confirm **Restart to update**. Portable Windows copies, macOS builds and Linux builds do not look for updates automatically.
- **Optional account sign-in and registration:** If you choose **Sign in** or **Register**, Work Time opens Clerk's hosted page in your system browser. Clerk and, if you choose it, Google handle the sign-in and return basic account claims (`openid email profile`) to Work Time; Work Time does not request Calendar access for sign-in and never asks for your password. Access and refresh tokens are stored in your operating system's credential storage (Keychain on macOS, Credential Manager on Windows, or keyring on Linux). Clerk's privacy policy is at <https://clerk.com/legal/privacy>; Google's is at <https://policies.google.com/privacy>.
- **Optional sync:** If you sign in and a sync service is configured, Work Time sends your account access token and the app records you choose to sync (tasks, focus history, breaks and water logs) to the configured sync service running on Cloudflare Workers with a D1 database. The service verifies your token with Clerk, stores only the signed-in account's synced records, and does not store OAuth tokens, collect Activity data or run timers. Cloudflare's privacy policy is at <https://www.cloudflare.com/privacypolicy/>. Without a configured sync service, signing in alone does not upload your work.

## Your choices and deletion

You can use Work Time fully offline without signing in. Optional integration prompts are controlled by you: Activity and each AI-limits tool stay off until enabled, and sync is only used when configured and you have signed in. In the Account panel, **Delete account** removes the signed-in account's to-dos, focus history, breaks and water logs from the sync service and this computer, then signs you out; your Clerk sign-in itself remains unless you delete it with Clerk. Local profiles can be removed by deleting their data folder. Exports remain on your computer until you delete them.

## Changes

This policy describes the current open-source application. Material changes will be made in this repository with an updated effective date. It does not cover third-party services, whose own privacy policies are linked above.
