# Tasks

## 1. Rust Git Metadata Helpers & Dependency Setup

- [x] 1.1 Add `notify` to `src-tauri/Cargo.toml` and verify `cargo check --manifest-path src-tauri/Cargo.toml` resolves and compiles cleanly
- [x] 1.2 In `src-tauri/src/git.rs`, derive `PartialEq, Eq` on `WorktreeInfo` and `RepoInfo`, expose `pub(crate) fn inspect_repo_sync` and `pub(crate) fn resolve_git_common_dir(path: &str) -> Option<PathBuf>` (handling both standard repos and linked worktrees with relative fallback), and add unit tests covering `resolve_git_common_dir` and `RepoInfo` equality (`cargo test --manifest-path src-tauri/Cargo.toml`)

## 2. Rust Event-Driven Git Watcher

- [x] 2.1 Create `src-tauri/src/git_watcher.rs` with path filtering (`HEAD`, `worktrees`, `worktrees/<name>`, `worktrees/<name>/HEAD`, `worktrees/<name>/gitdir`, ignoring `index`, `objects/`, `refs/`, `logs/`, `*.lock`), `common_git_dir` watch grouping, dynamic attachment of `<common_git_dir>/worktrees` when created later, 200ms per-repo debouncing, `spawn_blocking` repo inspection, `RepoInfo` cache deduplication, `"git-repo-updated"` emission, graceful degradation on watcher init error, and clean `shutdown()`; add Rust unit tests covering path filtering, deduplication, and watch-map diffing (`cargo test --manifest-path src-tauri/Cargo.toml`)
- [x] 2.2 Implement async Tauri commands `git_sync_watchers(projects)` and `git_probe_non_git_projects(projects)` (pure `.git` `stat` check before running `inspect_repo_sync` or attaching a watch) in `src-tauri/src/git_watcher.rs`, ensuring locks are never held across blocking `git` or filesystem calls, and add unit tests for the non-Git `.git` probe (`cargo test --manifest-path src-tauri/Cargo.toml`)
- [x] 2.3 Wire `GitWatcher` into `src-tauri/src/lib.rs` (managed state, command registration, and `shutdown()` inside `RunEvent::Exit`) and verify with `cargo check --manifest-path src-tauri/Cargo.toml`

## 3. Frontend Store Sync & External Removal Reconciliation

- [x] 3.1 Add `GitRepoUpdatedEvent` and `WatchedProjectInput` types in `src/types.ts` and typed wrappers (`gitSyncWatchers`, `gitProbeNonGitProjects`) in `src/lib/tauri.ts`; verify TypeScript compiles via `pnpm build`
- [x] 3.2 Update `src/store/useAppStore.ts` to add `applyExternalRepoInfo(projectId, repoInfo)` with structural equality short-circuiting, external worktree removal cleanup (`terminalSessions.destroyMany`, clearing `tabsByWorkspace`/`activeTabByWorkspace`/`agentStateByTabId`/`agentSummaryByWorkspace`, active workspace fallback to `project.path`, discreet toast), `removingWorktreePaths` guard in `removeWorktree` to prevent duplicate toasts/cleanup, and a reactive `useAppStore.subscribe` watcher sync pipeline; verify TypeScript compiles via `pnpm build`
- [x] 3.3 Update `src/App.tsx` to subscribe to `"git-repo-updated"` via `subscribeTauriEvent` and add a window `focus` listener that calls `gitProbeNonGitProjects` only when at least one open project has `isGitRepo === false`; verify TypeScript compiles via `pnpm build`

## 4. Integration & Full Verification

- [x] 4.1 Run `pnpm build`, `cargo test --manifest-path src-tauri/Cargo.toml`, and `cargo build --manifest-path src-tauri/Cargo.toml` and confirm 0 errors and 0 warnings
- [ ] 4.2 Verify end-to-end in `pnpm tauri dev`: confirm external `git switch`/`git checkout`, `git worktree add/move/remove/prune`, detached HEAD, external removal of an active worktree (fallback to root + single toast), UI-initiated removal (single toast), and `git init` in an open non-Git folder followed by window focus all update the UI reactively without redundant refreshes
