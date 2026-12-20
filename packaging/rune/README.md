# Rune test package notices

`.github/workflows/rune-package.yml` builds Work Time on GitHub-hosted runners. Pull requests and ordinary manual runs create offline test packages. Only manual runs from `main` with **production** checked can build production candidates. No run publishes a release.

The workflow supplies four reviewed public values only for production candidates. To change them, confirm the values with the provider and Worker owners, including the Worker’s accepted public client ID. Update the workflow and `PRODUCTION_SHA256` in `build.py` together in a reviewed change. The pin is the SHA-256 hex digest of the four UTF-8 values in `KEYS` order, separated by one LF each, no trailing LF. Use bare HTTPS origins without a trailing slash for issuer and sync, and the hosted HTTPS `/sign-up` URL for registration. Never enter a secret in these settings.

The Linux x64 tarball contains the executable and `LICENSES/`. `linux.py` collects the locked Linux dependency inventory and license files at packaging time, reusing the existing Rune notice tree for the same pinned revision. Windows and macOS stage these files under `LICENSES/`:

- `LICENSE` (repository root) → `LICENSES/LICENSE` — Work Time, Apache-2.0.
- `rune/ui/assets/fonts/OFL.txt` → `LICENSES/FONT-LICENSES.txt` — bundled Figtree, Bricolage Grotesque and Fredoka fonts, SIL Open Font License 1.1.
- `Rune-LICENSE.txt` → `LICENSES/RUNE-LICENSE.txt` — Rune, MIT, from `anomalyco/rune` at the pin in `rune/Cargo.toml`.
- `Rune-THIRD_PARTY_NOTICES.md` → `LICENSES/RUNE-THIRD-PARTY-NOTICES.md` — Rune's own third-party notices, from the same revision.
- `notices/windows-x64/` → `LICENSES/THIRD-PARTY-NOTICES.md` and `LICENSES/THIRD-PARTY-LICENSES/` — the Windows x64 crate inventory from `cargo tree --locked -e normal --target x86_64-pc-windows-msvc` at `v0.1.0-alpha.2`, plus every upstream licence, copyright and notice file for those crates, preserving original relative paths (including nested files such as ring's `src/polyfill/once_cell/` and `third_party/fiat/` and ureq's `src/chunked/`), and the pinned Rune revision's own notice files under `rune-ee8292e/`.
- `notices/macos-arm64/` → the same layout for the macOS arm64 crate inventory from `cargo tree --locked -e normal --target aarch64-apple-darwin`.
- `icons/icon.ico` and `icons/icon.icns` — the Work Time app icons used by Rune bundling.

The two targets have different dependency sets (for example Windows links `windows-sys` and `windows-link`; macOS links `core-foundation` and `security-framework`), so each package carries its own complete inventory and licence texts. Shared-crate notice texts match the published Linux alpha.2 archive byte for byte. The packages are test builds: the Windows build is unsigned and the macOS build is ad hoc signed only (no Developer ID, no notarization).

The workflow also uploads the assembled `LICENSES/` folder beside the standalone Windows exe so it has companion notices without unzipping the portable zip.
