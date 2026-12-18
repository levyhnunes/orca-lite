# Proposal

## Why

The Git diff viewer currently renders only compact unified hunks (`--unified=3`), which makes it hard to understand surrounding functions, imports, or control flow when reviewing pending changes or commit history. Adding an opt-in full-file diff toggle lets users inspect the entire file with inline additions and deletions whenever extra context is needed, while keeping default browsing fast and low-memory.

## What Changes

- Add an optional `fullFile` parameter to the `git_working_diff` and `git_commit_diff` Tauri commands so Git can stream full-file unified diffs on demand with a dedicated bounded streaming cap (higher than compact hunks, while still terminating oversized diffs early).
- Add a per-file "Full file" toggle in the `GitDiffView` header bar (available for both **Changes** and **History**) that resets automatically to compact hunks when switching files, commits, or tabs.
- Preserve scroll position across compact/full toggles by anchoring on the visible line (or jumping to the first changed line with top margin), keep the existing diff visible during mode reload to prevent flicker, omit the redundant top `@@ -1,N +1,M @@` separator when the whole file is displayed, and provide a quick "Show changes only" action on truncation banners.
- Harden diff viewer performance for large files: precompute visual line lengths and update virtualized row offsets incrementally in `GitDiffView`, and bound `commitDiffCache` by total byte budget as well as entry count with mode-scoped cache keys.

## Capabilities

### New Capabilities
- `diff-full-file-view`: Per-file full-file unified diff viewing mode in the Git panel (Changes and History), including toggle visibility, automatic reset on navigation, scroll anchoring, bounded streaming/truncation handling, and memory/scroll performance guarantees.

### Modified Capabilities
<!-- No existing capability requirements are modified. -->

## Out of Scope

- GitHub-style incremental hunk expansion ("expand 20 lines up/down") between hunks.
- Clean full-file preview without diff markers or side-by-side (split) diff rendering.
- Syntax highlighting, inline editing, staging/unstaging hunks, or persisting the full-file toggle across files or app restarts (`state.json`).
- Global or panel-level keyboard shortcuts for toggling full-file mode.

## Impact

- **Backend**: `src-tauri/src/git.rs` (`git_working_diff`, `git_commit_diff`, `parse_diff_reader`, `synthesize_untracked_diff`, and unit tests).
- **Frontend IPC & Panel**: `src/lib/tauri.ts`, `src/components/GitPanel.tsx` (mode state reset, byte-bounded `LruCache`, mode-aware diff fetching).
- **Diff Parsing & Viewer**: `src/lib/gitDiff.ts` and `src/components/GitDiffView.tsx` (header toggle, truncation banner fallback action, single-hunk header elision, scroll anchoring, and incremental virtualizer offset updates).
