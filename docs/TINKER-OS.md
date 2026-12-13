# TinkerOS: a minimal Linux that only runs Tinker.click

A design, not yet implemented: a read-only Linux image of about 90 MB that boots straight into Tinker.click and nothing else.

## What the design is built around

These requirements come from `flatpak/com.gepsoft.tinker.yml`, `src-tauri/Cargo.toml` and `docs/ARCHITECTURE.md`, and they set the floor for how small the image can get:

| Tinker needs | Because of | What the OS must provide |
|---|---|---|
| WebKitGTK 4.1 + GTK3 | Tauri 2 on Linux | This is most of the image: about 95 MB uncompressed with JavaScriptCore and ICU |
| More than one OS window | `app_window.rs`, `desktop_widgets.rs`, `popups.rs`, `prompts_window.rs`, `pdf.rs` | A compositor that can stack windows, so not a single-window kiosk shell like `cage` |
| Sound, microphone, MIDI | GStreamer in WebKit, `midir` through ALSA | Plain ALSA. PipeWire and PulseAudio aren't needed |
| HTTPS | rustls with webpki-roots in Tinker, libsoup/GnuTLS in WebKit | ca-certificates, plus a correct clock (NTP at boot) |
| API keys in an OS keychain | `keyring` (Secret Service) | Either a Secret Service daemon or a code change (see below) |
| An updater, autostart and a tray icon | Tauri plugins | Turned off. The OS image updates itself instead |
| Whisper, Kokoro and Piper models, SoundFonts | Downloaded when needed | A writable `/data` partition, not the image |

The Windows `tinkerclick.exe` is 22 MB, so the Linux binary should be about 24 MB uncompressed.

## Architecture

```
UEFI ──► signed UKI (kernel + initramfs + cmdline, no bootloader)
           │ initramfs: pick slot A/B → dm-verity → mount squashfs root
           │            unlock /data (LUKS2, TPM2-bound, optional)
           ▼
     BusyBox init ─► eudev ─► seatd ─► iwd + dhcpcd ─► ntpd
           ▼
     labwc (as user "tinker", no panel/menu/keybinds) ─► tinkerclick (respawned on exit)
```

**Disk layout:** ESP (UKI A, UKI B) · root A (squashfs, read-only) · root B · `/data` (ext4 or f2fs: `$HOME`, the library DB, keystore, models, Wi-Fi config).

## Main choices

- **Build system: Buildroot**, kept as a `BR2_EXTERNAL` tree in `os/` in this repo. It has packages for WebKitGTK 4.1, labwc, Mesa and cargo, and it builds the smallest images with a reproducible defconfig. It also supports arm64 (for example a Raspberry Pi 5) with a second defconfig. Ruled out:
  - **Alpine:** good for a prototype, but around 2× the size.
  - **Yocto:** works, but is heavy to maintain for one app.
  - **Debian slim:** more than 300 MB.
- **libc: glibc.** WebKit is tested most on glibc, and the Rust build doesn't need any musl workarounds.
- **Compositor: labwc**, about 1 MB on top of wlroots. It handles Tinker's extra windows, widgets and dialogs. Its config disables every menu and key binding, and an autostart script runs Tinker in a respawn loop.
- **Graphics: Mesa built without LLVM** (libLLVM alone is about 100 MB). Drivers: `iris` (Intel), `virgl` (VMs) and `softpipe` as the fallback. AMD's `radeonsi` would bring LLVM back in, so AMD hardware would be a separate, larger image variant.
- **Audio:** GStreamer core plus a small set of plugins (`alsasink`, `alsasrc`, `opus`/`vorbis`, `webrtcdsp` if the microphone needs echo cancellation).
- **ICU:** a filtered data file with only the locales Tinker ships, about 12 MB instead of 30.
- **Fonts:** Inter or Noto Sans, plus Noto Color Emoji in COLRv1 format (about 4 MB), because generated apps use a lot of emoji.
- **No D-Bus in the image** if the kiosk changes below go in. `NO_AT_BRIDGE=1` stops the accessibility bridge from looking for one.

## Estimated size (x86_64, zstd squashfs)

| Component | Compressed |
|---|---|
| Kernel (drivers built in, no modules) + Intel GPU firmware | 9 MB |
| glibc, libstdc++, BusyBox, eudev, seatd | 3 MB |
| WebKitGTK 4.1 + JavaScriptCore | 30 MB |
| ICU (filtered) | 5 MB |
| GTK3, GLib, cairo, pango, harfbuzz, fontconfig, freetype, gdk-pixbuf | 10 MB |
| libsoup3, glib-networking, GnuTLS, ca-certificates | 3 MB |
| GStreamer subset + alsa-lib | 5 MB |
| Mesa (iris, virgl, softpipe) + libdrm, libepoxy | 8 MB |
| labwc, wlroots, libinput, xkbcommon | 3 MB |
| Fonts | 4 MB |
| iwd, dhcpcd | 2 MB |
| tinkerclick | 9 MB |
| **Total** | **≈ 90 MB** (about 250 MB uncompressed) |

- **Memory:** 2 GB is the practical minimum because of WebKit's processes.
- **Boot time:** under 5 seconds to the input box on an SSD.
- **The floor:** a Tauri app can't get much below about 75 MB. Going lower would mean replacing WebKitGTK with WPE WebKit, which Tauri doesn't support.

## Changes Tinker would need (`kiosk` cargo feature)

1. **Keystore:** replace the `keyring` backend with a file on `/data`, encrypted with the `chacha20poly1305` and `argon2` crates Tinker already uses. The `/data` encryption key would be bound to the TPM. The `/security` startup password keeps working on top of this.
2. **Remove** the updater, autostart, tray icon and notifications plugins, and the "Run at startup" setting.
3. **Power commands:** add `/power-off` and `/reboot`, since there's no desktop to shut down from.
4. **Links:** open external links in the in-app browser view, because `xdg-open` has nowhere to send them.
5. **Prompt hint:** tell the model it is running on TinkerOS with only BusyBox, so command-running apps don't call tools that aren't installed.
6. **Wi-Fi setup:** read a `wifi.conf` from the ESP on first boot. A Wi-Fi card inside the app (talking to iwd) could come later.
7. **Printing:** keep GTK's built-in print-to-file backend so `/export-to-pdf` still works without CUPS.

## Updates and security

- **Updates:** signed RAUC bundles install to the inactive A/B slot. The new slot is marked good only after Tinker starts, and a failed boot rolls back automatically.
- **Hardening:**
  - Secure Boot with your own keys, which sign the UKI.
  - dm-verity on the root filesystem.
  - No getty and no SSH in the production image. A dev image adds dropbear and a serial console.
  - Tinker runs as an unprivileged user and gets GPU and input access through seatd.

## Phases

| Phase | Work | Result |
|---|---|---|
| 0 | Prototype on Alpine in QEMU: labwc, ALSA only, no D-Bus | Proves Tinker runs without a desktop (1–2 days) |
| 1 | Buildroot external tree and x86_64 defconfig | Image boots to Tinker in QEMU |
| 2 | Trim the kernel config, ICU, Mesa and fonts, measuring each step | Meets the ≈ 90 MB budget |
| 3 | The `kiosk` cargo feature | No keychain or desktop dependencies left |
| 4 | RAUC A/B updates, Secure Boot, LUKS on `/data` | Ready to ship |
| 5 | Real Intel hardware, then a Pi 5 defconfig | Hardware coverage |

## Open decisions

- **Target hardware.** Intel iGPU plus VMs keeps the image near 90 MB. AMD GPUs add about 40 MB (LLVM), and broad Wi-Fi firmware adds 5–30 MB.
- **Local models.** If Ollama or llama.cpp should run on the device, the image grows a lot. As designed, it uses cloud providers or a model server on the network.
- **Desktop widgets.** labwc supports them. Without them and the extra windows, `cage` would be slightly simpler but would show one window at a time.
