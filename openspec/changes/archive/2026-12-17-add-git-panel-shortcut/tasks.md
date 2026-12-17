# Tasks

## 1. Global Shortcut Wiring

- [x] 1.1 Add `{ type: "toggleGitPanel" }` to `GlobalShortcut` and match `⌘⇧G` (`e.metaKey && e.shiftKey && !e.ctrlKey && !e.altKey` with `key === "g"`) in `src/lib/shortcuts.ts`; verify `pnpm build` typechecks with no unused or unhandled union cases.
- [x] 1.2 Handle `toggleGitPanel` in the single capture-phase `keydown` listener in `src/App.tsx` via a ref to the current Git repo state and `handleToggleGitPanel`, intercepting and toggling only when `activeWorkspacePath` is set and `isGitRepo` is true; verify toggling opens/closes the Git panel and refreshes Git status on open while ignoring non-Git workspaces, modals, and non-terminal form controls.

## 2. Discreet Shortcut Hint & Discoverability

- [x] 2.1 Add a discreet inline `⌘⇧G` hint (`hidden shrink-0 font-mono text-[10px] sm:inline`) inside the right-side Git branch pill in `src/components/TabBar.tsx`, increase the button's `max-w` from `180px` to `220px`, adjust active-state hint contrast (`text-accent-text/70` vs `text-fg-muted/80`), and include `(⌘⇧G)` in its tooltip; verify the hint renders cleanly at standard widths, hides below `sm`, and stays legible when active.
- [x] 2.2 Update Git toggle/close tooltips to include `(⌘⇧G)` in `src/components/ActivityBar.tsx`, `src/components/TitleBar.tsx`, `src/components/StatusBar.tsx`, and `src/components/GitPanel.tsx`; verify every Git trigger tooltip shows `(⌘⇧G)` when enabled for a Git repository.
- [x] 2.3 Add `{ label: "Toggle Source Control", keys: ["⌘", "⇧", "G"] }` to `SHORTCUTS` in `src/components/EmptyState.tsx`; verify the Empty State displays the new shortcut row alongside existing shortcuts.

## 3. Verification

- [x] 3.1 Run `pnpm build`, `cargo test --manifest-path src-tauri/Cargo.toml`, and `cargo build --manifest-path src-tauri/Cargo.toml` and confirm all succeed with 0 errors and 0 warnings.
