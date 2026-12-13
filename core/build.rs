//! Embeds the system prompt blocks (`prompts/blocks/<id>.md`): writes
//! `blocks.rs` with one `(id, text)` per file, sorted by id, so a new block
//! file needs no code change.

use std::path::Path;

fn main() {
    // Read at run time, not with `env!`: a build-script binary compiled in a
    // worktree that shares this target dir would otherwise keep its path.
    let manifest = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let dir = Path::new(&manifest).join("prompts").join("blocks");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut ids: Vec<(String, String)> = std::fs::read_dir(&dir)
        .expect("core/prompts/blocks")
        .filter_map(|e| {
            let path = e.ok()?.path();
            let id = path.file_name()?.to_str()?.strip_suffix(".md")?.to_string();
            Some((id, path.display().to_string()))
        })
        .collect();
    ids.sort();
    let mut out = String::from("pub const BLOCKS: &[(&str, &str)] = &[\n");
    for (id, path) in &ids {
        println!("cargo:rerun-if-changed={path}");
        out.push_str(&format!("    ({id:?}, include_str!({path:?})),\n"));
    }
    out.push_str("];\n");
    let dest = Path::new(&std::env::var("OUT_DIR").unwrap()).join("blocks.rs");
    std::fs::write(dest, out).unwrap();
}
