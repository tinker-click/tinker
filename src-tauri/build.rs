fn main() {
    // generate_context! embeds the window icon at compile time, so a new icon
    // must force the crate to rebuild.
    println!("cargo:rerun-if-changed=icons");
    let mut attributes = tauri_build::Attributes::new();
    // The tray icon needs Common Controls 6 (its functions are found by name
    // only there). Tauri's manifest goes into the app alone; linked in here,
    // the unit test executables get it too and can start.
    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    if msvc {
        attributes = attributes
            .windows_attributes(tauri_build::WindowsAttributes::new_without_app_manifest());
        let manifest = std::env::current_dir()
            .unwrap()
            .join("windows-app-manifest.xml");
        println!("cargo:rerun-if-changed={}", manifest.display());
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
        println!("cargo:rustc-link-arg=/WX");
    }
    tauri_build::try_build(attributes).expect("failed to run tauri-build");
}
