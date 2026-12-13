# Building Tinker.click for macOS

`scripts/build-macos.sh` has two modes.

## 1. A local `.app` for /Applications

No Apple account needed. The app is ad-hoc signed, so it runs on the Mac that built it.

```bash
scripts/build-macos.sh app --install
```

This builds `target/release/bundle/macos/Tinker.click.app` and copies it to `/Applications`. Without `--install` it only builds; drag the app over yourself.

Prerequisites: Xcode command line tools (`xcode-select --install`), [Rust](https://rustup.rs), [CMake](https://cmake.org/download/) (`brew install cmake`, for whisper.cpp), and Node.js (or `cargo install tauri-cli --version "^2"`).

The first time an app asks for the camera or microphone, macOS shows its own prompt. To reset a denied permission: `tccutil reset Camera com.gepsoft.tinker` (or `Microphone`).

## 2. A notarized DMG for distribution

### One-time setup

1. Join the [Apple Developer Program](https://developer.apple.com/programs/) (paid).
2. Create a **Developer ID Application** certificate: Xcode → Settings → Accounts → Manage Certificates → `+` → *Developer ID Application*. (Or create it at developer.apple.com → Certificates and import the `.cer` into Keychain Access.)
3. Find the identity name:
   ```bash
   security find-identity -v -p codesigning
   ```
   Use the full string, e.g. `Developer ID Application: Your Name (ABCDE12345)`. The part in parentheses is your Team ID.
4. Create an **app-specific password** at [appleid.apple.com](https://appleid.apple.com) → Sign-In and Security → App-Specific Passwords.
5. Store notarization credentials in your keychain once:
   ```bash
   xcrun notarytool store-credentials tenkts-notary \
     --apple-id you@example.com --team-id ABCDE12345 --password <app-specific-password>
   ```

### Build

```bash
export APPLE_SIGNING_IDENTITY="Developer ID Application: Your Name (ABCDE12345)"
export NOTARY_PROFILE=tenkts-notary
scripts/build-macos.sh dmg
```

Instead of `NOTARY_PROFILE` you can set `APPLE_ID`, `APPLE_PASSWORD` (the app-specific password) and `APPLE_TEAM_ID`.

The script then:

1. builds a universal (Intel + Apple silicon) `Tinker.click.app`, signed with the hardened runtime and the camera/microphone entitlements from `src-tauri/Entitlements.plist`;
2. submits the app to Apple's notary service, staples the ticket, and packs the app as `Tinker.click_<version>_universal.app.tar.gz` for the app's self-update (`docs/SERVER.md`, "Installing an update from the app");
3. packs it into a DMG with an Applications shortcut, signs the DMG, notarizes and staples it;
4. checks it with `stapler validate` and `spctl`.

Notarization usually takes a few minutes. The result is `target/universal-apple-darwin/release/bundle/Tinker.click_<version>_universal.dmg`, which opens on any Mac without Gatekeeper warnings, even offline.

### Troubleshooting

- **Notarization rejected**: `xcrun notarytool log <submission-id> --keychain-profile tenkts-notary` lists the reason.
- **`errSecInternalComponent` while signing**: unlock the keychain (`security unlock-keychain login.keychain`) or run from a normal Terminal session, not over SSH.
- **Camera missing after install**: make sure you launched the signed build; `navigator.mediaDevices` only exists when `Info.plist` has the usage descriptions (they live in `src-tauri/Info.plist`).

## 3. The Mac App Store

A sandboxed build signed for the Mac App Store: `scripts/build-macos.sh appstore`. See `docs/MACOS_APPSTORE.md`.
