# Proposal

## Why

Today, Orca Lite only refreshes Git repository metadata (`repoInfoByProjectId`) on startup, project addition, UI-initiated worktree creation/removal, opening the Git panel, or clicking "Refresh Git Status". When a user or an AI coding agent runs `git worktree add/remove/prune/move`, `git checkout`/`git switch`, or `git init` from a terminal or outside the app, the Sidebar, TitleBar, TabBar, and StatusBar remain stale until manually refreshed.

## What Changes

- Add a lightweight, event-driven Git metadata watcher in Rust (`notify`) that monitors only each Git repository's common `.git` metadata (`HEAD` and `worktrees/`), never watching working trees or build directories (`node_modules`, `target`, etc.).
- Debounce, coalesce, and deduplicate repository inspections in Rust, emitting a `git-repo-updated` Tauri event only when a project's `RepoInfo` actually changes.
- Sync watched projects reactively from the frontend store on hydration, project add/remove, and manual refresh, and stop watchers cleanly on app exit.
- Reconcile external worktree removals automatically in the store: destroy terminal sessions/tabs belonging to removed worktrees, clean up workspace state, fall back to the project root if the removed worktree was active, and show a discreet toast (suppressing duplicate toasts for UI-initiated removals).
- Add a lightweight window-focus check limited strictly to non-Git projects (`isGitRepo === false`) using a metadata-only `.git` existence check so folders initialized later with `git init` automatically become Git workspaces and attach watchers without polling or watching non-Git roots.

### Out of Scope

- Working-tree dirty state, modified file counts, or ahead/behind badges on Sidebar worktrees.
- Automatic live-refreshing of `GitPanel` pending changes, commit history, or diffs while the panel is open.
- Detecting arbitrary non-Git directory deletion (`rm -rf <worktree>` without `git worktree remove` or `git worktree prune`).

## Capabilities

### New Capabilities

- `reactive-worktrees`: Reactive synchronization of Git worktree lists, checked-out branch/HEAD metadata, newly initialized Git repositories, and external worktree removal cleanup across the workspace UI.

### Modified Capabilities

<!-- None. Existing `git-panel-shortcut` requirements are unaffected. -->

## Impact

- **Rust backend**:
  - `src-tauri/Cargo.toml`: add `notify` crate for native OS filesystem notifications (`FSEvents` on macOS, `ReadDirectoryChangesW` on Windows, `inotify` on Linux).
  - `src-tauri/src/git.rs`: derive `PartialEq, Eq` on `RepoInfo`/`WorktreeInfo`, expose common-git-dir resolution and synchronous inspection helper for watcher use, and add unit tests.
  - `src-tauri/src/git_watcher.rs` (new module): `GitWatcher` managed state, Tauri commands (`git_sync_watchers`, `git_probe_non_git_projects`), path filtering, per-repo debouncing, `RepoInfo` deduplication, and clean shutdown.
  - `src-tauri/src/lib.rs`: register `GitWatcher` state, commands, and clean shutdown in `RunEvent::Exit`.
- **Frontend**:
  - `src/lib/tauri.ts`: typed wrappers for watcher sync/probe commands and `git-repo-updated` event payload type in `src/types.ts`.
  - `src/store/useAppStore.ts`: `applyExternalRepoInfo` action with structural equality guard, external worktree cleanup + active-workspace fallback + deduplicated toast, and reactive watcher sync subscription.
  - `src/App.tsx`: subscribe to `git-repo-updated` and trigger lightweight non-Git project probe on window focus.
