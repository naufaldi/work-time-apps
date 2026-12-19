# Deploy Work Time sync

Start with the [environment boundaries](environments.md). These steps require approval for the target environment. Before any hosted change, confirm the domain owner, Clerk instance, Cloudflare account, Worker name and origin, and D1 name and ID. Stop if any are unknown or shared across staging and production.

## Check locally first

From the repository root with Bun, Node and the [Rune prerequisites](../rune/README.md) installed:

```sh
bun install --frozen-lockfile
bun run check
bunx wrangler d1 migrations apply DB --local --config sync-service/wrangler.jsonc
bunx wrangler deploy --dry-run --config sync-service/wrangler.jsonc
cd rune
WORK_TIME_TEST_D1=1 cargo test --locked -p work-time-rune -- account::tests::sync_flow account::tests::account_delete --test-threads=2
```

These checks use local storage and a Clerk fixture. They need no hosted credentials. The [checked-in config](../sync-service/wrangler.jsonc) has a placeholder database ID. Don't use it for a remote deploy.

## Set up Clerk Production

1. Verify the approved production domain and Clerk's required DNS records. Enable public sign-up without an invitation list or waitlist. Check that the hosted sign-in and sign-up pages are reachable over HTTPS.
2. Create a **public** desktop OAuth client. Require authorization code with PKCE (S256), allow `openid email profile` and register `http://127.0.0.1/callback`. Rune selects a free loopback port at runtime. Use the default Account Portal `/oauth-consent` on the same origin as `/sign-up` for direct registration.
3. Enable Google for sign-up and sign-in. Configure a production Google web OAuth client with the exact redirect URI shown by Clerk, not the desktop loopback URL. Enter its credentials in Clerk's Google connection. Complete Google's public audience and consent requirements. A Google app limited to test users won't work for public registration.
4. Record the public issuer, desktop client ID and hosted sign-up URL for the [desktop build](releases.md). The Worker needs that same desktop client ID, not the Google client ID.

## Bind the Worker to D1

1. For first setup, create an empty D1 database for this environment. For updates, confirm the existing ID and recovery point. Never import staging data. Keep a private deployment config based on the checked-in template, preserving paths to [worker.ts](../sync-service/worker.ts) and [migrations](../sync-service/migrations/). Set the target Worker name, approved route and D1 name and ID. Keep the binding named `DB`.
2. Review the pending migrations against that database. Apply them there before serving traffic. Confirm [0001_sync.sql](../sync-service/migrations/0001_sync.sql) and its triggers are present. Check compatibility with the previous Worker before an upgrade.
3. Set `WORK_TIME_CLERK_CLIENT_ID` as a public Worker variable. Have the operator enter the matching instance's `CLERK_SECRET_KEY` into the Worker's encrypted secret field. Never put secrets in git, command arguments, logs, build settings or support messages.
4. Deploy the reviewed Worker version. Preserve the secret binding on updates. Check the active version's database ID, client ID, secret **type** and routes. Disable unintended preview routes and request logging that could expose tokens or records. Record the version and HTTPS origin for recovery.

## Verify before distribution

- Expect `200` from `GET /v1/health` and `401` from `GET /v1/account` without credentials. Health alone doesn't check Clerk or D1. Use the isolated tests for wrong-client rejection and deletion behavior. Never send a production token to staging.
- With approved test identities, complete registration and sign-in, including the Google return to the app. A provider prompt doesn't count. Use two clean profiles for one account. Create a task offline in the first, reconnect and confirm it appears once in the second. Edit it there and check the first profile receives the change.
- Sign in with a different test account in a fresh profile. It must see none of the first account's work. Stop distribution on any mismatch. Record results without account details, tokens or callback URLs.

## Rotate credentials

For a suspected leak, isolate the affected service and have the operator revoke the exposed key promptly. Review access and affected sessions. Issue a fresh key in that instance, replace the encrypted Worker secret and verify authenticated sync before restoring traffic. Never restore a compromised key.

For routine rotation, if the provider allows overlap, install and test the replacement first, then revoke the previous key and test again. Treat a Worker secret update as a deployment. Rotate Google credentials separately in Google and Clerk. Neither server secret belongs in a desktop update.

## Roll back without losing work

Pause distribution. If the service might write incorrect data, suspend traffic to the affected Worker only. Restore a known compatible Worker version with the same D1 binding, current safe secret and matching client ID. If the schema is incompatible, keep traffic paused and fix forward.

Keep local profiles, pending changes and D1 intact. An empty database or an old snapshot can lose [deletion fences](../sync-service/README.md#storage-contract) that prevent a stale device from restoring deleted work. Repeat the verification above before reopening access.
