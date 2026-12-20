# Rune test package notices

`.github/workflows/rune-package.yml` is the single Work Time desktop packaging workflow. It builds Work Time on GitHub-hosted runners. Pull requests and ordinary manual runs create offline test packages. Only manual runs from `main` with **production** checked can build production candidates. A production run also assembles a `work-time-release-assets` artifact with clearly named downloads, `SHA256SUMS.txt` and `INSTALL.md`. No run publishes a release; publication stays an explicit, reviewed step.

The workflow supplies four reviewed public values only for production candidates. To change them, confirm the values with the provider and Worker owners, including the Worker’s accepted public client ID. Update the workflow and `PRODUCTION_SHA256` in `build.py` together in a reviewed change. The pin is the SHA-256 hex digest of the four UTF-8 values in `KEYS` order, separated by one LF each, no trailing LF. Use bare HTTPS origins without a trailing slash for issuer and sync, and the hosted HTTPS `/sign-up` URL for registration. Never enter a secret in these settings. `build.py` verifies that packaged binaries contain every configured value and no staging, development, secret, preview or test-clock markers.

## Package formats

- **Windows x64:** `rune bundle` creates a portable folder and ZIP. `work-time.exe` is statically linked against the CRT and the standalone release asset is byte-identical to the executable in the portable folder. The standalone exe has no companion files, so the release also includes `WorkTime-<version>-windows-x64-LICENSES.zip`; its `LICENSES/` folder is the same notice set bundled in the portable ZIP. The build is unsigned.
- **macOS Apple Silicon:** `rune bundle --format app --sign-identity -` creates the ad hoc signed, not notarized app bundle for macOS 13.0 or later. `macos_dmg.py` stages `Work Time.app`, an `Applications` symlink to `/Applications`, `LICENSES/` and `INSTALL.txt`, then `hdiutil` writes a compressed UDZO DMG. The workflow mounts the DMG read-only and checks the layout, symlink, signature, bundle id, minimum macOS version, notices and `--licenses` output from the mounted app.
- **Linux x64:** `linux.py` collects the complete locked Linux dependency inventory and license files at packaging time, reusing the existing Rune notice tree for the same pinned revision. `rune bundle --format appimage` builds the AppImage with `appimagetool` 1.9.1 (pinned by release tag and SHA-256) and `squashfs-tools`. The AppImage contains the release binary, `dev.naufaldi.worktime.desktop`, the 256px PNG icon derived from the existing `icon.ico`, and the notices under `usr/share/work-time-rune/LICENSES/`. The workflow extracts it with `--appimage-extract` to compare the binary and notices, then runs an isolated fresh-profile smoke test.

Windows and macOS stage these notices under `LICENSES/`:

- `LICENSE` (repository root) → `LICENSES/LICENSE` — Work Time, Apache-2.0.
- `rune/ui/assets/fonts/OFL.txt` → `LICENSES/FONT-LICENSES.txt` — bundled Figtree, Bricolage Grotesque and Fredoka fonts, SIL Open Font License 1.1.
- `Rune-LICENSE.txt` → `LICENSES/RUNE-LICENSE.txt` — Rune, MIT, from `anomalyco/rune` at the pin in `rune/Cargo.toml`.
- `Rune-THIRD_PARTY_NOTICES.md` → `LICENSES/RUNE-THIRD-PARTY-NOTICES.md` — Rune's own third-party notices, from the same revision.
- `notices/windows-x64/` → `LICENSES/THIRD-PARTY-NOTICES.md` and `LICENSES/THIRD-PARTY-LICENSES/` — the Windows x64 crate inventory from `cargo tree --locked -e normal --target x86_64-pc-windows-msvc`, plus every upstream licence, copyright and notice file for those crates, preserving original relative paths (including nested files such as ring's `src/polyfill/once_cell/` and `third_party/fiat/` and ureq's `src/chunked/`), and the pinned Rune revision's own notice files under `rune-ee8292e/`.
- `notices/macos-arm64/` → the same layout for the macOS arm64 crate inventory from `cargo tree --locked -e normal --target aarch64-apple-darwin`.
- `icons/icon.icns`, `icons/icon.ico` and `icons/icon.png` — the Work Time icons used by Rune bundling and the Linux AppImage.

The two static notice trees have different dependency sets (for example Windows links `windows-sys` and `windows-link`; macOS links `core-foundation` and `security-framework`), so each package carries its own complete inventory and licence texts. Shared-crate notice texts match the published Linux alpha.2 archive byte for byte. The Windows build is unsigned and the macOS build is ad hoc signed only (no Developer ID, no notarization).

`release.py` assembles the production release artifact as `WorkTime-<version>-windows-x64.exe`, `WorkTime-<version>-windows-x64-LICENSES.zip`, `WorkTime-<version>-macos-arm64.dmg`, `WorkTime-<version>-linux-x64.AppImage`, `INSTALL.md` and `SHA256SUMS.txt`, and rejects invalid versions or missing/empty inputs.
