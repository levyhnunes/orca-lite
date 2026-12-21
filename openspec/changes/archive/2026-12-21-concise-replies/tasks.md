## 1. Guidance

- [x] 1.1 Add the short-reply lines to the delivered message footer in `messaging.rs` and update its tests (`cargo test --manifest-path src-tauri/Cargo.toml`)
- [x] 1.2 Add the short-exchange guidance to the `orca-lite` skill in `agent_hooks.rs`, including its "Receiving" example, and assert it in the skill test

## 2. Verification

- [x] 2.1 Run `pnpm build`, `cargo test --manifest-path src-tauri/Cargo.toml`, and `cargo build --manifest-path src-tauri/Cargo.toml` and confirm 0 errors and 0 warnings
