# Rune test package notices

`.github/workflows/rune-package.yml` builds unsigned test packages of the native Rune app on GitHub-hosted runners and copies the files in this folder into each package under `LICENSES/`:

- `LICENSE` (repository root) — Work Time, Apache-2.0.
- `rune/ui/assets/fonts/OFL.txt` — bundled Figtree, Bricolage Grotesque and Fredoka fonts, SIL Open Font License 1.1.
- `Rune-LICENSE.txt` — Rune, MIT, from `anomalyco/rune` at the pin in `rune/Cargo.toml`.
- `Rune-THIRD_PARTY_NOTICES.md` — Rune's own third-party notices, from the same revision.
- `Rust-dependencies.txt` — every crate in `rune/Cargo.lock` with version, license expression and source, generated from `cargo metadata --locked` at `v0.1.0-alpha.2`.
- `icons/icon.ico` and `icons/icon.icns` — the app icons carried over from the former Tauri app before it was removed in NAU-439, so the packaging key does not depend on `src-tauri/`.

The packages are test builds: the Windows build is unsigned and the macOS build is ad hoc signed only (no Developer ID, no notarization).
