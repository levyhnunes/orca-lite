//! Compiles the Tauri app's own Rust modules into this crate: same commands, same tests.
//! Only Tauri itself is swapped out, for `src/host.rs`.

use std::{env, fs, path::Path};

const SHARED: [&str; 5] = ["agent_hooks", "git", "git_watcher", "messaging", "store"];

fn main() {
    let out = env::var("OUT_DIR").unwrap();
    for module in SHARED {
        let source = format!("../../src-tauri/src/{module}.rs");
        println!("cargo::rerun-if-changed={source}");
        let mut code = fs::read_to_string(&source)
            .unwrap_or_else(|e| panic!("{source}: {e}"))
            .replace("#[tauri::command]", "")
            .replace("use tauri::", "use crate::host::")
            .replace("tauri::async_runtime", "crate::host::async_runtime")
            // Agent messages go to the GPUI terminals.
            .replace(
                "use crate::pty::PtyManager;",
                "use crate::host::PtyManager;",
            );
        // `include!` puts the module after its first item: its own docs become plain notes.
        code = code
            .lines()
            .map(|line| {
                line.strip_prefix("//!")
                    .map_or(line.to_string(), |rest| format!("//{rest}"))
            })
            .collect::<Vec<_>>()
            .join("\n");
        if module == "store" {
            // Both apps may run at once, and each one saves its whole state.
            code = code.replace("\"state.json\"", "crate::persist::STATE_FILE");
        }
        assert!(
            !code.contains("tauri::"),
            "{source} gained a new Tauri dependency"
        );
        fs::write(Path::new(&out).join(format!("{module}.rs")), code).unwrap();
    }
}
