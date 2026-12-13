//! Generates the Swift bindings: `cargo run -p tinker-ffi --features bindgen --bin uniffi-bindgen`.

fn main() {
    uniffi::uniffi_bindgen_main()
}
