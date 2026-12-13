# Vendored crates

## whisper-rs-sys 0.15.0

The crate as published on crates.io (without `.cargo-ok`, `.cargo_vcs_info.json`, `Cargo.toml.orig` and
`Cargo.lock`), used through `[patch.crates-io]` in the root `Cargo.toml`, with one change in `build.rs`:

The upstream build script adds the `/utf-8` C++ flag and links `advapi32` under `cfg!(target_os = "windows")`,
which tests the machine running the build script, not the target. Building for Android from Windows then fails:
clang reads `/utf-8` as a file ("no such file or directory") and the linker has no `-ladvapi32`. Here they
depend on the target (`CARGO_CFG_TARGET_OS`, and `TARGET` for the MSVC-only flag). Building for Windows is unchanged.

Drop this copy and the patch once a whisper-rs-sys release tests the target. 0.15.0 was the latest on 2026-11-01.
To update it, copy the new crate over this folder and apply the change again.
