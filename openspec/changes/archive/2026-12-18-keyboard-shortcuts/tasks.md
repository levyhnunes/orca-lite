# Tasks

## 1. Cross-Platform Shortcut Registry & Persistence Schema

- [x] 1.1 Refactor `src/lib/shortcuts.ts` into the single cross-platform shortcut registry: export `IS_MAC`, `ShortcutActionId`, `ShortcutCategory`, `KeybindingsMap`, platform defaults (macOS and Windows/Linux terminal-safe bindings including `prevWorktree`, `nextWorktree`, `prevProject`, `nextProject`, and `openShortcuts`), event-to-chord recorder/parser, validation helpers (require modifier, conflict detection, terminal/OS caution list), `matchGlobalShortcut(e, keybindings)`, and formatters (`formatShortcut`, `formatShortcutTokens`, `formatShortcutPair`); update `src/lib/terminalSessions.ts` to reuse `IS_MAC`, and verify typechecking passes cleanly.
- [x] 1.2 Add `keybindings?: Record<string, string | null>` and `shortcutHints?: boolean` to `PersistedState` in `src/types.ts` and `src-tauri/src/store.rs` (`HashMap<String, Option<String>>` and `Option<bool>` with `#[serde(default, skip_serializing_if = ...)]`), add Rust serialization and legacy-deserialization unit tests in `src-tauri/src/store.rs`, and verify with `cargo test --manifest-path src-tauri/Cargo.toml`.

## 2. Store State, Explorer Navigation & Click Hints

- [x] 2.1 Add `keybindings`, `shortcutHints`, ephemeral `shortcutHint`, and session-scoped `lastWorkspaceByProjectId` state plus actions (`setKeybinding`, `resetKeybinding`, `resetAllKeybindings`, `setShortcutHints`, `showShortcutHint`, `cycleProjectWorktree`, `cycleVisibleProject`) in `src/store/useAppStore.ts`, hydrating and persisting only overrides/disabled flags via the existing reactive persistence pipeline; verify worktree cycling wraps and expands collapsed projects, project cycling respects `projectFilterIds` and recalls per-project last workspace, and stale/unknown persisted keybindings are ignored safely.
- [x] 2.2 Wire `App.tsx` global `keydown` handler to pass `store.keybindings` into `matchGlobalShortcut`, handle `prevWorktree`, `nextWorktree`, `prevProject`, `nextProject`, and `openShortcuts`, keep the Git panel open only when the destination workspace is a Git repository, and add `ShortcutsModal` open state to `modalOpenRef`; verify all global shortcuts work on macOS and non-macOS defaults and remain suppressed when modals or non-terminal form controls are focused.

## 3. Dynamic Labels, Click Hints & Sidebar Auto-Scroll

- [x] 3.1 Replace hardcoded `⌘` strings with dynamic formatted shortcuts from `src/lib/shortcuts.ts` across `TitleBar.tsx`, `ActivityBar.tsx`, `Sidebar.tsx`, `TabBar.tsx`, `StatusBar.tsx`, `ProjectFilterMenu.tsx`, `GitPanel.tsx`, `EmptyState.tsx`, and `App.tsx` (hiding inline badges/suffixes when a binding is disabled), and verify no hardcoded `⌘` shortcut hints remain outside OS-native emoji picker hints.
- [x] 3.2 Add an isolated `memo`-wrapped `StatusBarShortcutHint` slot in `src/components/StatusBar.tsx` and trigger `showShortcutHint` from pointer click handlers on shortcut-backed controls (New Tab, Close Tab, Toggle Sidebar, Toggle Source Control, Open Folder, Filter Projects, Reset Zoom, Open Shortcuts, and switching worktree/project rows in `Sidebar.tsx`), verifying hints appear briefly on click without overlapping the terminal or firing on keyboard invocation.
- [x] 3.3 Add `scrollIntoView({ block: "nearest" })` for the active project/worktree row in `src/components/Sidebar.tsx` when `activeWorkspacePath` changes while the sidebar is mounted, verifying keyboard navigation keeps the active row scrolled into view.

## 4. Keyboard Shortcuts Modal

- [x] 4.1 Create `src/components/ShortcutsModal.tsx` (extending `Modal` with optional width sizing if needed) featuring search filtering, categorized shortcut groups (`Navigation`, `Tabs`, `Workspace`, `View`) plus the grouped `Switch to Tab 1–9` entry, interactive key recording with `Escape` cancel, modifier requirement, conflict resolution ("Replace" / "Cancel"), terminal/OS risk warnings, clear/disable, individual reset, Reset All, and the `"Show shortcut hints when clicking UI actions"` toggle; wire Activity Bar (`Keyboard` icon) and `EmptyState` triggers, and verify end-to-end recording, conflict handling, disable, and reset behavior.

## 5. Final Verification

- [x] 5.1 Run `pnpm build`, `cargo test --manifest-path src-tauri/Cargo.toml`, and `cargo build --manifest-path src-tauri/Cargo.toml` and confirm 0 errors and 0 compiler/bundler warnings.
