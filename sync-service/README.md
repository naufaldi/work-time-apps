# Work Time sync

Rune keeps SQLite per local profile. The Worker stores only the signed-in account's synced records in D1. It does not run timers, collect activity or store OAuth tokens. Sign-in alone does not enable hosted sync.

## Local checks

Contributor standards, fix commands and the review checklist: [`CONTRIBUTING.md`](../CONTRIBUTING.md).

From the repository root, with Bun and Node installed:

```sh
bun install --frozen-lockfile
bun run check
bunx wrangler d1 migrations apply DB --local --config sync-service/wrangler.jsonc
bunx wrangler deploy --dry-run --config sync-service/wrangler.jsonc
cd rune
WORK_TIME_TEST_D1=1 cargo test --locked -p work-time-rune -- account::tests::sync_flow account::tests::account_delete --test-threads=2
```

Each D1 test fixture starts a fresh local Worker with its own database and redirects Clerk verification to the fixture's loopback server. The default Rune suite still uses the Bun SQLite implementation.

## Storage contract

The Worker checks each bearer token with Clerk's [OAuth verification endpoint](https://clerk.com/docs/reference/backend-api/tag/oauth-access-tokens/post/oauth_applications/access_tokens/verify). Only the configured OAuth client and a live user subject are accepted. Account IDs in request bodies have no authority.

`POST /v1/push` validates the whole batch. A D1 batch checks the generation and inserts operations in chunks below D1's value limit. The unique account/operation key runs the merge trigger only on first delivery. Fields with later hybrid clocks win independently; a true tombstone sticks regardless of clock order. The trigger discards the upload payload after merging. Only changed records advance the pull cursor.

`GET /v1/changes` reads the epoch and page in one batch. Follow `more` with the returned cursor. Pages are capped at 20 records to bound response size even for six 64 KiB fields per record. `GET /v1/account` returns the current generation and deletion time. `POST /v1/account/delete` advances the confirmed epoch and clears that account's rows in one transaction. Repeating the same deletion returns the original result without erasing newer work. Stale generations return 410.

## Hosted setup (separate approval required)

1. Create a dedicated D1 database and replace the zero placeholder in `wrangler.jsonc` with its ID in the deployment configuration. Keep the binding named `DB`. Apply `migrations/` to that database before serving requests. This is an empty database bootstrap, not an import of an existing sync server.
2. Configure the public `WORK_TIME_CLERK_CLIENT_ID` and the matching instance's `CLERK_SECRET_KEY` as a Worker secret for the key only. Never put the key in desktop builds, git, command arguments or logs.
3. Deploy the Worker, check `/v1/health` and verify the authenticated flow with two synthetic profiles before pointing the desktop `WORK_TIME_SYNC_URL` at its HTTPS origin (without `/v1`). Health alone does not exercise Clerk or D1.

To stop hosted use, disable the endpoint in desktop configuration or roll back the Worker while retaining the database. Do not roll back by dropping tables or repointing clients at an empty database: that would lose deletion fences.
