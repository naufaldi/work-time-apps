# Windows per-user setup

An optional, opt-in setup for Windows x64 that installs Work Time for the current user and adds a Start menu shortcut. The standalone portable executable stays available: running it directly never installs anything or creates a shortcut.

- Default install folder: `%LOCALAPPDATA%\Programs\Work Time` (current user only, no administrator prompt).
- Start menu: `Work Time` shortcut under the current user's Start Menu Programs folder, targeting the installed `work-time.exe`; an `Uninstall Work Time` shortcut sits beside it.
- Removal: Windows Settings → Apps → Work Time → Uninstall, or the Start menu uninstall shortcut. Removal deletes the installed files, shortcuts and per-user uninstall entry, and leaves Work Time app data in `%APPDATA%\dev.naufaldi.worktime` untouched.
- Notices: the installer copies `LICENSES/` beside the executable. The executable and setup are Authenticode-signed when a reviewed publisher is configured in `packaging/rune/windows-trust.json`; while that list is empty they are unsigned like the portable standalone exe, so SmartScreen may warn. Do not bypass security controls.
- On Finish, **Open Work Time now** starts the app once. **Start Work Time when I sign in to Windows** is separate and off by default. Neither starts a timer. Silent updates do neither and preserve your choice.
- Work Time must be closed while setup replaces it, and closing its window only hides it. If it is still open when you choose **Install**, setup stops before changing anything and explains how to quit: right-click the Work Time icon near the clock, choose **Quit**, then **Try again**. **Go back** returns to the wizard, where you can cancel and keep the version you have. Setup never closes Work Time itself, so a running focus is never cut short. While Work Time is open, a silent setup changes nothing and exits with a non-zero code; with `/LOG` it also records the reason.
- The setup published with 0.1.0-alpha.5 and earlier has no such check. It shows "DeleteFile failed; code 5" instead: quit Work Time from the tray icon, then choose **Try again**. Don't choose **Skip**, which leaves the old program in place.
- To stop opening at sign-in, press Windows+R, enter `shell:startup` and delete the Work Time shortcut. Uninstall also removes the startup shortcut created by setup. Portable launch never runs setup.

## Updates from inside the app

Work Time runs this setup itself to [update an installed copy](../../rune/README.md#updates-windows-setup-only). Three things here are part of that contract:

- `AppId` and the default per-user folder stay the same, so a newer setup replaces the older copy in place.
- The asset stays `WorkTime-<version>-windows-x64-setup.exe`, and `ProductName`, `ProductVersion` (with any `-alpha.N`) and `OriginalFilename` in its version details match. The app refuses a setup that says anything else.
- The setup must be signed by a publisher the installed app already names. Changing publisher needs one release that names both.

## Build and test

`.github/workflows/rune-windows-setup.yml` builds an offline test setup on manual non-production runs, and on pull requests that change the workflow, `handoff-crypto.ps1` or `build.ps1`. Other non-production packaging runs get the same build and install test at the end of the `windows-x64` job in `rune-package.yml`, reusing the release executable that job just built instead of compiling twice. A manual run from `main` with **production** checked builds a private production candidate with the same reviewed settings and guard as `packaging/rune/build.py`; it does not publish a release. It also requires the console-free GUI Work Time executable and a `handoff_public_key` input: the production setup is encrypted with RSA-OAEP-SHA256 wrapping an AES-256-CBC/HMAC-SHA256 envelope, the plaintext setup is deleted on the runner, and only the encrypted handoff and checksums are uploaded as the production artifact. No plaintext production binary is placed in public artifacts. Test builds also run an encryption/decryption roundtrip check.

Production setup builds with the local provider sign the wrapped app executable before packaging and sign the setup executable inside `build.ps1` with `-Sign`; `packaging/rune/verify-windows-signature.ps1` verifies the app and setup (including signed VersionInfo metadata) and writes receipts before the install test, checksums and encrypted handoff. The release workflow also has an opt-in SignPath provider (disabled by default; app signed then setup signed remotely, with returned artifacts verified before distribution); this private encrypted-handoff workflow explicitly refuses SignPath in production because uploading an unsigned production setup to a GitHub artifact would conflict with its no-plaintext-production-artifact guarantee until an approved confidential flow exists. The trust contract, provider configuration, metadata requirements and remote-signer constraints are documented in [packaging/rune/README.md](../rune/README.md#windows-publisher-signing).

For public release candidates, the `windows-x64-setup` job in `.github/workflows/rune-package.yml` runs only for production dispatches and builds the same per-user setup in parallel with the Linux, Windows portable and macOS jobs, including its checksummed plaintext setup in the combined release-assets artifact; non-production packaging runs build the test setup at the end of the `windows-x64` job from that job's executable. The encrypted setup workflow remains the way to produce a private handoff before publication.

On `windows-latest`, the workflow:

1. builds Work Time with `packaging/rune/build.py` and packages it with `packaging/windows-setup/build.ps1` using the runner's Inno Setup 6;
2. runs `test_setup.py` policy checks and `packaging/rune` guard tests;
3. runs `test-install.ps1` on a fresh runner using the default per-user install folder and Start menu group: portable launch leaves no install or shortcut, the setup installs the exact exe and notices, creates the shortcut and per-user uninstall entry with an as-invoker manifest, launches the installed app from the shortcut, and then uninstalls while preserving an app-data sentinel;
4. runs `test-running.ps1` with a focus running and with Work Time hidden in the tray: setup stops before replacing anything, going back and silent runs leave the program, focus and data alone, and quitting from the tray menu lets the upgrade finish;
5. captures matched before/after Explorer screenshots of the Start menu group folder and uploads test setup/checksums/evidence (or the encrypted production handoff for production dispatch).

Interactive Windows Start menu search/indexing is not driven on a hosted runner; the test proves the shortcut is written to the per-user Start Menu Programs path with the correct name, target and working directory, and that launching it starts the installed app. Search indexing itself stays a manual check on a real Windows profile.

## Local commands

```pwsh
python -B -m unittest discover -s packaging/windows-setup -p "test_*.py"
./packaging/windows-setup/build.ps1 -Version 0.1.0-alpha.5 -Exe rune/target/release/work-time.exe -OutputDir windows-setup-out
./packaging/windows-setup/test-install.ps1 -SetupExe windows-setup-out/WorkTime-0.1.0-alpha.5-windows-x64-setup.exe -PortableExe rune/target/release/work-time.exe -Version 0.1.0-alpha.5 -EvidenceDir windows-setup-evidence
```

The setup source is `work-time-setup.iss`; `build.ps1` invokes `ISCC.exe` from Inno Setup 6.3 or newer (the `windows-latest` runner ships Inno Setup 6.7.1). Do not add an Inno Setup install step to the workflow or downgrade the runner's version.
