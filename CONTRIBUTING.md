# Contributing to Work Time

Work Time is the native Rust app in [`rune/`](rune/README.md) (Rust 1.99.1, pinned in
[`rune/rust-toolchain.toml`](rune/rust-toolchain.toml)) plus the Bun/TypeScript sync service and
fixtures in [`sync-service/`](sync-service/README.md) and [`e2e/`](e2e/) (Bun 1.4.4, pinned by
`packageManager` in [`package.json`](package.json)). Humans and agents use this file and the shared
check below as the single source for contribution standards.

## One check command

From the repository root:

```sh
bun run check:all
```

It runs only read-only checks and never rewrites tracked files:

1. `bun install --frozen-lockfile` (verifies the lockfile and installs dependencies when needed)
2. `bun run check`: Biome lint/format/import check, `tsc --noEmit`, and `bun test sync-service`
3. `cargo fmt --all --check` in `rune/`
4. `cargo clippy --locked --workspace --all-targets -- -D warnings` in `rune/`
5. `cargo test --locked --workspace` in `rune/` (needs `bun` on `PATH`; account tests run two
   devices against `e2e/sync-fixture.ts`)

For a narrower loop, the same commands are available as `bun run check:typescript` and
`bun run check:rust`. `bun run check` is the existing TypeScript-only check used by the
deployment guide.

The PR workflow [`.github/workflows/checks.yml`](.github/workflows/checks.yml) runs these same
scripts on every pull request and reports a green check even when no code check applies, so it can
be marked required in branch protection. It selects work by changed path:

| Changed paths                                                                          | Check                                                                      |
| -------------------------------------------------------------------------------------- | -------------------------------------------------------------------------- |
| Non-markdown `rune/**`                                                                 | `bun run check:rust` (Rust toolchain pinned by `rune/rust-toolchain.toml`) |
| `sync-service/**`, `e2e/**`, `package.json`, `bun.lock`, `biome.json`, `tsconfig.json` | `bun run check:typescript`                                                 |
| Markdown docs (`*.md`, including `rune/` module docs)                                  | `bun run check:typescript` (Biome checks Markdown; no Rust)                |
| Combined Rust and TypeScript/doc paths, or `.github/workflows/checks.yml`              | `bun run check:all`                                                        |
| Other paths with no applicable check (for example `LICENSE`, `packaging/`)             | No-op success                                                              |

TypeScript-only and Markdown-only changes skip the expensive Rust workspace tests. Because Rune's
account tests use the Bun sync fixture, run `bun run check:all` locally before changing
`sync-service/` or `e2e/`. The workflow reports a check on every PR; marking **Contributor checks**
as a required status check is a repository branch-protection setting, outside repository files.

## Fix failures

Run fixes locally and review the diff. CI never auto-fixes.

| Failure                       | Fix                                                                                                                                                                   |
| ----------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Biome formatting              | `bun run format`                                                                                                                                                      |
| Biome lint/import ordering    | `bunx biome check --write .` (safe fixes only; fix the rest by hand)                                                                                                  |
| TypeScript types or Bun tests | Fix the code/test, then `bun run check`                                                                                                                               |
| rustfmt                       | `cd rune && cargo fmt --all`                                                                                                                                          |
| Clippy or rustc warning       | `cd rune && cargo clippy --fix --locked --workspace --all-targets` (commit/stash first or add `--allow-dirty`; review the diff), or fix by hand; then rerun the check |
| Cargo tests                   | Fix the code/test, then `cd rune && cargo test --locked --workspace`                                                                                                  |

Add a narrow reason when a suppression is genuinely required:

- Prefer `#[expect(lint, reason = "why")]` when the lint should warn again once the exception is
  obsolete; `#[allow(lint, reason = "why")]` is accepted for shared test modules that need it in
  every target. `clippy::allow_attributes_without_reason` rejects unreasoned suppressions.
- Every `unsafe` block carries a `// SAFETY: ...` comment naming the invariant that makes it sound;
  `clippy::undocumented_unsafe_blocks` enforces this.

Never weaken an assertion, delete a test, or regenerate an expected schema/snapshot just to get
green. Change an expectation only with a requirement or a confirmed wrong test, and say which.

## Project standards

### KISS

Make the smallest direct change that satisfies the behavior. Add an abstraction when a second
consumer needs it, not preemptively. Reuse the existing typed models and helpers:

- [`rune/core/src/model.rs`](rune/core/src/model.rs) keeps the one representable timer state in
  `Phase`. Add a new state to that enum and its exhaustive matches instead of adding parallel
  booleans or string conventions.
- [`rune/ui/src/button.rs`](rune/ui/src/button.rs) maps the three tactile button sizes through one
  `Tactile::metrics()` table instead of repeating size constants in each builder.
- Long UI view builders and behavior tests are often legitimately long. There is no line-count or
  cognitive-complexity lint: split a function when it has a clear name and responsibility, not to
  reach a number.

### DRY

Define each rule once and let every caller read that definition:

- [`sync-service/protocol.ts`](sync-service/protocol.ts) owns the `KINDS` allow-list and `validate`;
  [`sync-service/store.ts`](sync-service/store.ts) owns `mergeFields` (per-field last-writer-wins
  and the sticky tombstone). Do not copy a second allow-list or merge rule into another handler.
- Duplication that has already drifted is a review target, not an automatic gate. The loopback
  OAuth response helpers in [`rune/src/account/auth.rs`](rune/src/account/auth.rs) and
  [`rune/src/calendar/oauth.rs`](rune/src/calendar/oauth.rs) are an example: the account copy
  flushes and shuts down the write side for Windows browsers, while the calendar copy does not.
  A shared loopback helper is a small follow-up, not part of an unrelated change. The repeated
  `local(ms)`/`hhmm` helpers in `rune/src/{calendar,today,history,water}/copy.rs` are the same
  kind of review candidate.
- Some copies are intentionally independent test oracles and must stay separate:
  [`rune/core/src/sync_schema.rs`](rune/core/src/sync_schema.rs) and
  [`rune/core/tests/baseline_migrations.rs`](rune/core/tests/baseline_migrations.rs) pin expected
  SQL separately so a migration change cannot update both sides at once. Keep schema, migration
  and water expectations independent; "deduplicating" them would weaken the proof.

### Readability and maintainability

- Names say what; comments explain why, especially non-obvious platform or timing rules.
- Use typed domain errors and enums (existing `thiserror` errors, `AuthError`, `Phase`) instead of
  stringly conventions. Read the invariants in [`rune/CONTRACTS.md`](rune/CONTRACTS.md) before
  changing ownership, events, element keys or timer behavior.
- `rustfmt` defaults, Biome's recommended rules, strict `tsc`, and workspace Clippy
  (`clippy::all` with `-D warnings`) enforce mechanical style. Do not add competing formatters or
  linters; add a rule only for a concrete recurring gap with a documented reason.
- [`rune/CONTRACTS.md`](rune/CONTRACTS.md) records the edition exception: all crates use edition
  2024 except `work-time-core`, which stays on edition 2021 for now. rustfmt verifies each crate
  under its own edition; migrating `core` is a separate change, not a drive-by edit.

### Review checklist

- [ ] Is this the smallest direct change? Is any new abstraction used only once or speculative?
- [ ] Is each rule defined once? If code repeats, is it real drift risk or an intentional
      independent test oracle (schema/migration/snapshot expectations)?
- [ ] Do names and types convey intent, are errors typed, and do comments explain non-obvious
      "why" facts? Are `rune/CONTRACTS.md` invariants preserved?
- [ ] Does `bun run check:all` pass on the final tree without changing it?
- [ ] Is every lint suppression narrow and reasoned, and does every `unsafe` block have a
      `// SAFETY:` comment?
- [ ] Do tests cover the changed behavior while keeping independent expectations intact?
- [ ] Are product behavior, release/signing controls and existing platform coverage preserved?

## Automated versus review

| Automated by `bun run check:all`                                                                                               | Judged in review                                          |
| ------------------------------------------------------------------------------------------------------------------------------ | --------------------------------------------------------- |
| Formatting and import order (rustfmt, Biome)                                                                                   | Semantic duplication (for example OAuth loopback helpers) |
| Mechanical idioms (`clippy::all`, e.g. `needless_return`, `collapsible_if`, `clone_on_copy`, `copied`) and unused code/imports | Function size, complexity and abstraction quality         |
| TypeScript `any`, non-null `!`, unused variables, `const`, strict type errors                                                  | Naming, comment quality and test-oracle independence      |
| Lint suppressions need a reason; `unsafe` needs `SAFETY:`                                                                      | Whether a suppression or exception is justified           |

## Deliberately deferred

- **Python, PowerShell, Bash style linters:** the small packaging surface is covered by stdlib
  `unittest` suites and the Windows setup/update jobs; add a tool only if style churn recurs.
- **Duplication/complexity gates (jscpd, line limits, cognitive complexity):** thresholds are
  arbitrary, and tests/UI builders legitimately repeat. Keep duplication and size in review.
- **Clippy `pedantic`/`restriction` groups, unwrap/expect bans, clone gates:** noisy false
  positives across tests and platform code; not enabled.
- **Commit-message linting:** Conventional Commits is already required by the workspace rules.
- **Windows/macOS-only Clippy coverage:** the Linux check does not compile `cfg(windows)` or
  `cfg(macos)` code; the platform packaging and update workflows cover those builds. Add Windows
  Clippy only if a Windows-only lint regression appears.
