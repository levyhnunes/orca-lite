# Proposal

## Why

Global keyboard shortcuts in Orca Lite currently only match macOS `Cmd` (`metaKey`), hardcode `⌘` symbols across UI tooltips and badges, cannot be viewed or customized by the user, and do not provide keyboard navigation across worktrees or projects in the Explorer. Adding a unified, cross-platform, configurable shortcut system with Explorer navigation and discreet click-to-learn hints makes keyboard-first workflows viable on macOS, Windows, and Linux alike.

## What Changes

- Refactor `src/lib/shortcuts.ts` into a single cross-platform shortcut registry providing terminal-safe defaults for both macOS (`Cmd` / `Cmd+Shift` / `Cmd+Option`) and Windows/Linux (`Ctrl+Shift` / `Ctrl+Alt` / `Alt+1..9`), matching, and formatting.
- Replace hardcoded `⌘` shortcut labels across workbench tooltips, badges, and `EmptyState` with dynamic labels resolved from the active platform and user overrides.
- Add keyboard shortcuts to cycle between worktrees of the active project (`⌘⌥↑` / `⌘⌥↓` on macOS, `Ctrl+Alt+↑` / `Ctrl+Alt+↓` on Windows/Linux) and between visible projects in the Explorer (`⌘⇧↑` / `⌘⇧↓` on macOS, `Ctrl+Shift+↑` / `Ctrl+Shift+↓` on Windows/Linux), remembering each project's last active workspace and auto-scrolling the active item into view.
- Add a configurable Keyboard Shortcuts modal (`ShortcutsModal.tsx`, accessible via the Activity Bar, `EmptyState`, and `⌘/` / `Ctrl+Shift+/`) with search, grouped categories, interactive key recording, conflict/terminal-safety validation, individual/global reset, and shortcut disable support.
- Add discreet, temporary click-triggered shortcut hints in the `StatusBar` whenever the user clicks a UI control that has an enabled shortcut (configurable via a toggle in the Shortcuts modal).
- Persist custom keybinding overrides (`keybindings`) and `shortcutHints` preference in `state.json` via the existing store persistence pipeline.

## Out of Scope

- Multi-chord / Emacs-style key sequences (e.g., `Cmd+K Cmd+S`).
- Remapping terminal-internal keys handled by xterm or the shell (e.g., `Ctrl+C`, `Cmd+K` clear, `Cmd+V` / `Ctrl+Shift+V` paste).
- Rebinding individual `Select Tab 1..9` indices independently (exposed as a single grouped reference entry).
- Persisting per-project last-active worktree across app restarts (kept in memory per session).
- OS-level global hotkeys when Orca Lite is unfocused.

## Capabilities

### New Capabilities
- `keyboard-shortcuts`: Cross-platform global shortcut registry, user-configurable keybindings modal with validation and persistence, and discreet click-triggered shortcut hints in the Status Bar.
- `explorer-navigation`: Keyboard navigation across worktrees within a project and across visible projects in the Explorer, with per-project last-workspace memory and sidebar auto-scroll.

### Modified Capabilities
- `git-panel-shortcut`: Update Git panel shortcut matching, Tab Bar inline badge, tooltips, and Empty State display to use the platform-aware effective binding (including Windows/Linux defaults and user overrides/disable state) instead of hardcoded `⌘⇧G`.

## Impact

- **Frontend**: `src/lib/shortcuts.ts` (expanded registry + platform helpers), `src/lib/terminalSessions.ts` (reuse shared platform helper), `src/types.ts`, `src/store/useAppStore.ts`, `src/App.tsx`, `src/components/ShortcutsModal.tsx` (new), `src/components/StatusBar.tsx`, `src/components/Sidebar.tsx`, `src/components/ActivityBar.tsx`, `src/components/TitleBar.tsx`, `src/components/TabBar.tsx`, `src/components/ProjectFilterMenu.tsx`, `src/components/GitPanel.tsx`, `src/components/EmptyState.tsx`.
- **Backend**: `src-tauri/src/store.rs` (optional `keybindings` map and `shortcut_hints` flag on `PersistedState` + unit test coverage).
- **Runtime footprint**: Zero background timers or IPC overhead; click hints use one isolated memoized `StatusBar` slot with a single replaceable timeout, and shortcuts matching remains O(N) over ~15 entries in the single capture-phase `keydown` listener.
