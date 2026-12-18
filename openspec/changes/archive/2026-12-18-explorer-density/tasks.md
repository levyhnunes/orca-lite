# Tasks

## 1. Persisted State & Store Support

- [x] 1.1 Add `SidebarDensity = "compact" | "comfortable"` and optional `sidebarDensity?: SidebarDensity` to `PersistedState` in `src/types.ts`, and verify TypeScript accepts the new field.
- [x] 1.2 Add optional `sidebar_density: Option<String>` (with `#[serde(default, skip_serializing_if = "Option::is_none")]`) to `PersistedState` in `src-tauri/src/store.rs`, update the serialization and legacy-deserialization unit tests, and verify with `cargo test --manifest-path src-tauri/Cargo.toml`.
- [x] 1.3 Add `sidebarDensity` state, `setSidebarDensity`, `toggleSidebarDensity`, hydration validation (defaulting unknown/absent values to `"compact"`), and persistence snapshot wiring (omitting default `"compact"`) in `src/store/useAppStore.ts`, verifying state updates cleanly without extra persistence writes during hydration.

## 2. Explorer Sidebar & Appearance Modal UI

- [x] 2.1 Update `src/components/Sidebar.tsx` to read `sidebarDensity`, apply compact (`24px`/`22px`) vs. comfortable (`30px`/`28px`/`26px`, `space-y-1.5` project separation, aligned vertical indent guide) row styles to `ProjectItem`, and add a quick density toggle button in the Explorer header; verify both densities render cleanly and toggle in one click.
- [x] 2.2 Add a synchronized `Compact` / `Comfortable` Explorer density selector in `src/components/ThemeModal.tsx` and verify changing density from the modal immediately updates the Explorer and header toggle state.

## 3. Final Verification

- [x] 3.1 Run `pnpm build`, `cargo test --manifest-path src-tauri/Cargo.toml`, and `cargo build --manifest-path src-tauri/Cargo.toml` and confirm 0 errors and 0 compiler/bundler warnings.
