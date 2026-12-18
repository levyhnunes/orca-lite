//! Compiles the Tauri app's own `git.rs` into this crate: same commands, same tests.
//! Only the Tauri attribute and its task spawner are swapped out.

use std::{env, fs, path::Path};

fn main() {
    let source = Path::new("../../src-tauri/src/git.rs");
    println!("cargo::rerun-if-changed={}", source.display());
    let code = fs::read_to_string(source)
        .expect("git.rs")
        .replace("#[tauri::command]", "")
        .replace(
            "tauri::async_runtime::spawn_blocking",
            "crate::store::spawn_blocking",
        );
    assert!(
        !code.contains("tauri::"),
        "git.rs gained a new Tauri dependency"
    );
    fs::write(
        Path::new(&env::var("OUT_DIR").unwrap()).join("git.rs"),
        code,
    )
    .unwrap();
}
