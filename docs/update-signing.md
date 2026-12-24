# Sign Windows updates

An installed Work Time runs an update only if Windows accepts the publisher's signature **and** the owner signed the same file. The owner's signature exists because a signing foundation can sign many projects under one name. It is made on an offline computer, so neither GitHub nor the signing provider can push an update alone.

No owner key exists yet. `rune/update/owner-keys.json` is empty, so no release build can install an update.

## What you need

- A computer that stays offline while the key is in use, and a USB drive.
- [minisign](https://jedisct1.github.io/minisign/) 2.0.1 or newer, from its official releases. Check the download against the signature and public key on that page.
- `sign-update`, built from a reviewed commit on a computer you trust. It runs minisign and checks the result the way the app does. Copy both programs to the offline computer.

```sh
cd rune
cargo build --locked --release -p work-time-update --bin sign-update
```

## Make the key, once

On the offline computer:

```sh
minisign -G -E -p work-time.pub -s work-time.key
```

`-E` makes an Ed25519 key, the only kind the app accepts. Choose a long password when asked, and never use `-W`, which leaves the key without one.

- **Custody:** only the owner holds `work-time.key` and its password. They never go in this repository, GitHub secrets, CI, chat or a computer that is online.
- **Backup:** keep two copies of the encrypted key on separate offline drives in separate places, and the password somewhere else. Sign a test file from each copy before relying on it.
- **Spare key:** consider making a second key the same way, stored apart from the first, and adding both public keys. If one is lost, updates continue with the other.

## Add the public key

Copy the last line of `work-time.pub`, which starts with `RW`, into `rune/update/owner-keys.json`:

```json
{
  "keys": ["RW…"]
}
```

Send it as a reviewed pull request, and compare the merged line with the file on the offline computer. One malformed or repeated entry makes the app trust no key at all. The test `this_build_can_install_nothing_because_no_owner_key_is_pinned` fails on purpose at this point. Change it to expect the new key.

In-app install also needs a publisher in `packaging/rune/windows-trust.json`.

## The first build has to be installed by hand

Apps learn keys only when they are built, never from a download. Copies built before the key was added can't install an update signed with it. Ask people to download and run that first setup themselves. It upgrades in place and keeps their data. Every later update can come through the app.

## Sign a release

1. Finish Windows signing first. The file must not change afterwards, because the owner signs its exact bytes.
2. Take the setup and its line in `SHA256SUMS.txt` from the production run's `work-time-release-assets` artifact. That run verified the Windows signature of these exact bytes, whether the signer was SignPath or a local certificate. Copy the setup to the offline computer and carry the SHA-256 separately from the file.
3. Sign it:

   ```sh
   sign-update WorkTime-<version>-windows-x64-setup.exe <SHA-256> work-time.key work-time.pub
   ```

   Add the path to minisign at the end if it isn't on the `PATH`. Read the line it prints and check the version before typing the password. The tool refuses a wrong SHA-256, a setup without a Windows signature, any other file name and a signature that already exists. It can't tell whether the Windows signature is good. The packaging run checks that.
4. Copy only the new `WorkTime-<version>-windows-x64-setup.exe.minisig` back, and attach it to the draft release beside the setup. Then publish.

If the file is missing, apps show the version with a link to the release page and don't download it. A signature fits one version and one file. It can't be reused for another release.

## Replace a key

Add the new key beside the old one and release that build, signed with the **old** key. Once enough people have it, sign with the new key and remove the old one in a later release. Anyone who skipped the release with both keys needs one setup by hand.

- **Lost key, with a spare:** sign with the spare, and replace the lost key in that release.
- **Lost key, no spare:** installed apps can't be updated in place. Make a new key, add it, and ask people to run that setup by hand.
- **Stolen key or password:** the thief still needs Work Time's Windows publisher to sign their file and a way to put it on the release page. Check both accounts at once. Remove the key in a new release signed with the spare, or installed by hand if there is none. Apps that haven't updated keep trusting the stolen key, so tell people.

The signature proves who approved a file, not that it is the newest. Someone who controls the release page could hide a newer version, but can't make the app install an older one over a newer one.
