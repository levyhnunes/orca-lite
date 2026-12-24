# Design

## Context

See `proposal.md` for motivation and scope.

Currently, `repoInfoByProjectId` in `src/store/useAppStore.ts` is populated only by explicit `git_inspect_repo` calls (`hydrate`, `addProject`, manual "Refresh Git Status", opening `GitPanel`) and optimistic UI mutations (`createWorktree`, `removeWorktree`). The Rust backend (`src-tauri/src/`) has no filesystem watcher (`notify` is not in `Cargo.toml`) and emits backend-to-frontend events via `AppHandle::emit` (following the pattern in `agent_hooks.rs`, consumed via `subscribeTauriEvent` in `src/App.tsx`).

The primary constraint is Orca Lite's extreme runtime performance budget: minimal RAM, CPU, GPU VRAM, DOM nodes, and IPC overhead, with zero redundant background work.

## Goals / Non-Goals

**Goals:**
- React within ~200–300ms to external `git worktree add/remove/prune/move`, `git checkout/switch`, branch rename, and detached HEAD transitions across macOS, Windows, and Linux.
- Keep idle CPU at 0% and generate zero OS watcher wakeups from normal source edits, builds, or dependency installs.
- Avoid duplicate OS watches when multiple open projects share the same Git common directory, and avoid redundant IPC/React re-renders when `RepoInfo` is unchanged.
- Reconcile externally removed worktrees cleanly (PTY teardown + workspace fallback + single toast) without racing UI-initiated removals.

**Non-Goals:**
- Watching working-tree files or `.git/index` for dirty badges or live `GitPanel` updates.
- Polling Git repositories on timers.
- Replacing `git worktree list --porcelain` with a custom `.git` parser (keeping `inspect_repo_sync` as the single source of truth in `git.rs`).

## Decisions

### 1. Native OS watcher scoped exclusively to `<git-common-dir>` (`notify`)
- **Decision**: Add `notify` (default features, `RecommendedWatcher`: FSEvents on macOS, ReadDirectoryChangesW on Windows, inotify on Linux) in a new `src-tauri/src/git_watcher.rs` module managed via `app.manage(GitWatcher::new(...))`.
- **What is watched**: For each Git project, resolve `<git-common-dir>` via `git rev-parse --path-format=absolute --git-common-dir` (with relative fallback for older Git). Watch:
  1. `<common_git_dir>` with `RecursiveMode::NonRecursive` (captures `HEAD` atomic renames and creation/deletion of `worktrees/`).
  2. `<common_git_dir>/worktrees` with `RecursiveMode::Recursive` when it exists, and dynamically attach it if a `worktrees` directory is created later (e.g., on the repo's first `git worktree add`).
- **Path filter**: Inside the watcher callback, accept events only when the path relative to `<common_git_dir>` is:
  - `HEAD`
  - `worktrees` (directory create/remove)
  - `worktrees/<name>` (worktree metadata dir create/remove)
  - `worktrees/<name>/HEAD` or `worktrees/<name>/gitdir`
  Ignore `index`, `objects/`, `refs/`, `logs/`, `COMMIT_EDITMSG`, `FETCH_HEAD`, and `*.lock` files.
- **Why not watch the project root (even `NonRecursive`)?** On macOS, FSEvents streams are inherently recursive in the kernel and only filtered in userspace by `notify`. Watching the project root would wake our watcher thread on every file edit in `node_modules/` or `target/`. Watching only `<common_git_dir>` completely isolates the watcher from working-tree churn.
- **Alternatives considered**:
  - *Periodic polling*: violates the zero-background-work goal and adds constant latency or CPU wakeups.
  - *`kqueue` on macOS*: requires one open file descriptor per file/dir and manual tracking of every worktree subdir; `FSEvents` uses a single lightweight stream per `.git` directory.
  - *Window-focus refresh for all repos*: misses changes made inside Orca Lite's own embedded terminals while the window stays focused, and spawns `N` git subprocesses on every Alt-Tab.

### 2. Shared watch registry, per-repo debounce, and Rust-side deduplication
- **Decision**: Key watches by canonical `<common_git_dir>`, mapping each common dir to the set of `{ project_id, project_path }` entries that belong to it.
  - When a relevant FS event arrives, mark that `common_git_dir` dirty and schedule a per-repo debounce window (~200ms) on a single lightweight Tokio coordinator task (no thread-per-repo).
  - After debounce settles, run `inspect_repo_sync(&project_path)` in `tauri::async_runtime::spawn_blocking` (never blocking the watcher callback or Tokio worker threads, and never holding the `GitWatcher` mutex across `git` execution).
  - Derive `PartialEq, Eq` on `RepoInfo` and `WorktreeInfo`. Cache the last emitted `RepoInfo` per `project_id` and emit `"git-repo-updated"` (`{ projectId, repoInfo }`) **only** when the new snapshot differs from the cache.
  - Also update the cache (or allow `applyExternalRepoInfo` in Zustand to short-circuit on structural equality) so UI-initiated `createWorktree` / `removeWorktree` / `refreshProjectGit` calls do not trigger redundant re-renders.
- **Alternatives considered**:
  - *Emitting raw FS paths to JS and calling `gitInspectRepo` from React*: adds an extra IPC round-trip per event and pushes deduplication complexity to the frontend.

### 3. Single reactive sync source + non-Git `git init` probe on window focus
- **Decision**:
  - Sync watched projects from `useAppStore` to Rust via `git_sync_watchers(projects: Vec<WatchedProjectInput>)` triggered from a single `useAppStore.subscribe` selector when `initialized` becomes `true` or `projects` changes (plus when `refreshProjectGit` discovers a folder became a Git repo).
  - For projects where `repoInfoByProjectId[id]?.isGitRepo === false`, attach a window `focus` listener in `App.tsx` that calls `git_probe_non_git_projects(projects)`. In Rust (`spawn_blocking`), this performs a pure `Path::new(&path).join(".git").exists()` `stat()` check (zero subprocesses). Only if `.git` now exists does Rust run `inspect_repo_sync`, attach the `.git` watcher, and emit `"git-repo-updated"`.
- **Alternatives considered**:
  - *Watching non-Git project roots for `.git` creation*: rejected due to the macOS FSEvents recursive wakeup problem described in Decision 1.

### 4. External worktree removal reconciliation and race prevention
- **Decision**: Add `applyExternalRepoInfo(projectId, nextInfo)` in `useAppStore.ts`:
  - Short-circuit (return unchanged state) if `nextInfo` is structurally equal to `repoInfoByProjectId[projectId]`.
  - Compute removed linked worktrees: paths present in previous `repoInfo.worktrees` (excluding `project.path` and `isMain`) that are absent from `nextInfo.worktrees`.
  - A disappeared path that is replaced by exactly one new path with the same branch (or the same detached HEAD) is a `git worktree move`: remap that workspace's tabs, agent state, and active path to the new location. Do not destroy its terminals and do not show the removal toast.
  - Track a module-level `removingWorktreePaths: Set<string>` in `useAppStore.ts` populated around UI-initiated `removeWorktree(...)` calls (cleared in `finally`).
  - For any removed worktree path **not** in `removingWorktreePaths`:
    1. Call `terminalSessions.destroyMany(collectTabIds(tabsByWorkspace, removedPaths))` to kill PTYs and dispose xterm instances cleanly outside React.
    2. Omit removed paths from `tabsByWorkspace`, `activeTabByWorkspace`, and `agentSummaryByWorkspace` (and their tab IDs from `agentStateByTabId`).
    3. If `activeWorkspacePath` was removed, fall back via `activateWorkspacePatch(..., project.path)`.
    4. Show a discreet toast (e.g., `Worktree "<branch>" was removed.` or `2 worktrees were removed.`).
  - If `nextInfo.isGitRepo` flips from `true` to `false` (e.g., `.git` deleted), apply the same cleanup to all previously linked worktrees.

### 5. Lifecycle and graceful shutdown
- **Decision**: Store `GitWatcher` in Tauri state (`app.manage(...)`) and call `git_watcher.shutdown()` in `RunEvent::Exit` alongside `PtyManager::kill_all()`, dropping the `notify` watcher and cancelling the debounce coordinator task cleanly. Also if `notify` initialization fails for any reason, degrade gracefully (log to stderr, keep manual refresh working) so watcher errors never block app startup (matching `AgentHookServer`).

## Performance & Invariant Impact

- **CPU**: 0% in idle and during normal working-tree edits/builds/installs; `git` subprocesses run only after a 200ms debounce of actual `HEAD` or `worktrees/` metadata changes. Non-Git focus probe uses only `stat(".git")` (~microseconds).
- **RAM**: Single `RecommendedWatcher` instance + one small `HashMap` of watched `<common_git_dir>` entries and cached `RepoInfo` structs + one Tokio coordinator task (~a few KB per open repo).
- **GPU VRAM & DOM nodes**: Zero impact — preserves the invariant of at most 1 mounted `<TerminalViewport>` and at most 1 active WebGL context; externally removed worktrees immediately destroy their `TerminalSession`s so background xterm buffers never leak.
- **IPC overhead**: Zero events during idle or unchanged metadata writes; at most one small JSON event (`git-repo-updated`) per debounced real change. PTY binary `Channel` hot path is completely untouched.
- **AGENTS.md invariants**:
  - Terminal lifecycle remains exclusively inside `TerminalSessionManager` (`destroyMany` called on external removal).
  - All new Rust commands (`git_sync_watchers`, `git_probe_non_git_projects`) are `pub async fn` using `spawn_blocking`, never holding locks across blocking I/O or `git` subprocesses.
  - Persistence remains exclusively driven by the existing `useAppStore.subscribe` queue (no imperative `savePersistedState` calls added).
  - Canonical path & worktree parsing stays exclusively in `git.rs`.

## Risks / Trade-offs

- **OS watcher event coalescing / missed events across machine sleep** → The existing manual "Refresh Git Status" menu item and `GitPanel` open refresh remain available as explicit fallbacks.
- **Race between UI `removeWorktree` and watcher event** → Mitigated by `removingWorktreePaths` guard in `useAppStore.ts` plus structural equality short-circuiting so neither duplicate toasts nor double cleanup occur.
- **Transient states mid-command (e.g., `git rebase` or `git worktree add` writing multiple files)** → Mitigated by the 200ms per-repo debounce window and ignoring `*.lock` files.
- **First worktree created on a repo where `.git/worktrees/` did not exist yet** → Mitigated by watching `<common_git_dir>` (`NonRecursive`) and dynamically attaching the recursive watch on `<common_git_dir>/worktrees` whenever it appears.
- **Deleted `.git` directory while watched** → Handle watch errors / missing paths gracefully by removing the stale watch entry and emitting updated `RepoInfo { is_git_repo: false, .. }`.
