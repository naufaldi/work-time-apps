//! Accounts, sync and data controls, proved the way a person meets them. The protocol and
//! session suites are main's `src-tauri/tests/{auth_flow,account_delete,sync_flow,
//! session_edits}.rs` (b0015af) on this module; the sync flows run against the real
//! `sync-service/` and a fake Clerk (`e2e/sync-fixture.ts`, under Bun).

use std::path::PathBuf;

mod account_delete;
mod auth_flow;
mod panel;
mod service_flow;
mod session_edits;
mod support;
mod sync_flow;
mod water_sync;

/// The repository root, found from this crate's manifest, so the fixture runs the same from
/// the standalone harness and from the root crate.
pub fn repo_root() -> PathBuf {
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    loop {
        if dir.join("e2e/sync-fixture.ts").is_file() {
            return dir;
        }
        assert!(dir.pop(), "no e2e/sync-fixture.ts above the crate");
    }
}
