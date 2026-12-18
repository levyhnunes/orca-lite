# Design

## Context

See `proposal.md` for motivation and scope. Currently, `git_working_diff` and `git_commit_diff` in `src-tauri/src/git.rs` hardcode `--unified=3` and stream stdout through `parse_diff_reader` with fixed caps (`MAX_DIFF_BYTES = 256 KB`, `MAX_DIFF_LINES = 4,000`). On the frontend, `GitPanel.tsx` caches commit diffs in a module-level `LruCache(40)` keyed only by `workspace:commit:path`, and `GitDiffView.tsx` virtualizes variable-height wrapped rows by rebuilding `offsets: Int32Array` across all `N` lines—re-running character-by-character `estimateWrappedHeight()`—every time `useLayoutEffect` measures a wrapped row height change.

Enabling full-file diffs expands typical row counts from ~50–300 lines to 1,000–25,000 lines, exposing three scaling pressure points (Rust streaming caps, unbounded-byte LRU caching, and `O(N * lineLen)` scroll-time layout recomputation) that must be solved together.

## Goals / Non-Goals

**Goals:**
- Reuse Git's native unified diff engine (`--unified=<large>`) and the existing virtualized `GitDiffView` renderer for both Changes and History.
- Keep default file browsing identical in cost to today (`--unified=3`, 256 KB / 4k line cap) by resetting `fullFile` to `false` on navigation.
- Eliminate scroll-time string rescanning in `GitDiffView` so 25k-line diffs scroll at 60fps.
- Cap retained JS heap in `commitDiffCache` regardless of diff payload size.
- Provide flicker-free mode transitions and intuitive scroll anchoring.

**Non-Goals:**
- Incremental hunk expansion, side-by-side diffs, syntax highlighting, or persisted user preferences (see `proposal.md - Out of Scope`).

## Decisions

### 1. Native Git full-context unified diff (`--unified=9999999`) vs. separate file read + client merge
- **Decision**: Pass `--unified=9999999` (constant `FULL_FILE_UNIFIED_CONTEXT`) to `git diff` / `git diff-tree` when `full_file` is `true`, and keep `--unified=3` otherwise. For `untracked` files, pass the active `DiffLimits` into `synthesize_untracked_diff` so truncated untracked files can also benefit from the higher full-file cap.
- **Rationale**: Zero extra Git subprocesses, exact alignment between old/new line numbers and rename/copy detection (`-M`), 100% reuse of `parseUnifiedDiff` and `GitDiffView`, and clean cross-platform support. `9_999_999` safely fits in signed 32-bit `int` across all Git versions while exceeding every capped file line count (`25,000`).
- **Alternatives considered**: Fetching the raw file via `git show` / `fs::read` and merging hunks on the frontend—rejected because it adds a second IPC/subprocess path, complicates old-line numbering around deletions/renames, and duplicates Git's diff engine.

### 2. Mode-specific streaming caps in Rust (`DiffLimits`)
- **Decision**: Parameterize `parse_diff_reader`, `run_git_diff_bounded`, and `synthesize_untracked_diff` with `DiffLimits { max_bytes, max_lines }`:
  - Compact mode: `256 * 1024` bytes / `4,000` lines (unchanged).
  - Full-file mode: `2 * 1024 * 1024` bytes (2 MB) / `25,000` lines.
- **Rationale**: Real-world source files frequently exceed 4,000 lines; keeping the compact cap in full-file mode would truncate changes near EOF and under-report `+additions / -deletions`. At 2 MB / 25k lines, streaming still terminates the `git` child early on multi-MB generated/minified files while covering virtually all hand-written source files.
- **Alternatives considered**: Removing caps in full-file mode—rejected because opening a 50 MB lockfile or SQL dump would stall IPC and spike RAM.

### 3. Per-file state lifecycle in `GitPanel` (resets on navigation)
- **Decision**: Track `fullFile` as local state in `GitPanelContent`, synchronously resetting it to `false` whenever the active file identity changes (`activeTab`, `selectedCommitHash`, `activeFile?.path`), and never writing it to `useAppStore` or `state.json`.
- **Rationale**: Keeps rapid keyboard navigation (`ArrowUp`/`ArrowDown`) cheap (`--unified=3`) with zero accidental full-file subprocess bursts and zero persistence churn.
- **Alternatives considered**: Sticky panel-level or persisted toggle—rejected by user preference in favor of zero-overhead default browsing.

### 4. Byte-budgeted `LruCache` with mode-scoped keys
- **Decision**: Key `commitDiffCache` by `${workspacePath}:${selectedCommitHash}:${activeFile.path}:${fullFile ? "full" : "compact"}` and upgrade `LruCache` to accept an optional `maxBytes` + `sizeOf` estimator (`maxEntries = 40`, `maxBytes = 4 * 1024 * 1024`, estimating `result.diff.length * 2` bytes for UTF-16 JS strings). Entries individually exceeding `maxBytes` are skipped rather than clearing the entire cache.
- **Rationale**: Prevents 40 cached full-file diffs from quietly holding 80–160 MB in module-level memory even after closing the Git panel.
- **Alternatives considered**: Disabling caching for full-file diffs altogether—rejected because toggling back and forth on the same commit file benefits from instant cache hits when within budget.

### 5. Incremental virtualizer offsets in `GitDiffView`
- **Decision**:
  - When `parsedLines` changes, compute `visualLengths: Int32Array` once in a single pass (expanding `\t` to 8 columns).
  - Derive per-row `heights: Int32Array` and prefix-sum `offsets: Int32Array(N + 1)` when `parsedLines` or `viewportWidth` changes.
  - When `useLayoutEffect` detects measured DOM height differences for visible rows `[startIdx..endIdx]`, update `heights[idx]` in place and recompute `offsets` starting only from `minChangedIdx` onward in a tight integer loop (`offsets[i + 1] = offsets[i] + heights[i]`), without rescanning `line.content` strings.
- **Rationale**: Turns scroll-time layout reconciliation from `O(N * avgLineLen)` string scanning into `O(N - minChangedIdx)` integer addition (< 0.05 ms for 25,000 lines), keeping scroll jank-free.
- **Alternatives considered**: Fenwick tree / Binary Indexed Tree for `O(log N)` updates—unnecessary complexity since a contiguous `Int32Array` pass over 25k ints already runs in microseconds.

### 6. Flicker-free reload, scroll anchoring, and single-hunk elision
- **Decision**:
  - **Flicker-free toggle**: Distinguish "loading a new file" (shows centered loader) from "reloading the same file in a different diff mode" (keeps current `diffResult` rendered while showing a subtle spinner on the toggle button). Track the mode that produced the currently displayed `diffResult` so UI labels/elision always match the rendered payload.
  - **Scroll anchoring**: Before toggling mode on the same file, capture an anchor `{ newLine, oldLine }` from the first visible code line (or, if near the top of a compact diff where the user hasn't scrolled, use the first `+`/`-` line with ~5 lines of headroom). Once the new diff renders and `offsets` are computed, resolve the matching row index (exact `newLine`/`oldLine` match, or nearest line / first changed line fallback) and set `scrollRef.current.scrollTop` in `useLayoutEffect`. Switching to a different file keeps the existing reset to `scrollTop = 0`.
  - **Single-hunk elision**: In `parseUnifiedDiff` (or via an option `omitSingleFullHunkHeader`), when `fullFile` is active and the parsed diff has exactly one hunk starting at `oldStart <= 1 && newStart <= 1`, omit that leading `kind: "hunk"` row so line 1 sits cleanly at the top.

## Performance & Invariants Impact

- **RAM**: Bounded. Rust drops its temporary diff buffer immediately after IPC return (max 2 MB in full-file mode); `commitDiffCache` is strictly capped at `<= 4 MB` UTF-16 bytes across all cached commit diffs; `visualLengths`/`heights`/`offsets` use 3 compact `Int32Array`s (~300 KB total for a 25,000-line file).
- **CPU**: Improved on scroll (`GitDiffView` eliminates per-measurement character scans). No background polling or watchers added; `git` only runs full-context diff when the user explicitly clicks the toggle.
- **GPU VRAM & DOM nodes**: Unchanged. `GitDiffView` remains strictly virtualized (`visible rows + 2 * 25 overscan`), so DOM node count stays constant (~60–90 rows) even for a 25,000-line file.
- **IPC overhead**: Compact browsing is 100% unchanged (`<= 256 KB`). Full-file mode sends at most `2 MB` per explicit user toggle, strictly on-demand via async `spawn_blocking` commands.
- **AGENTS.md invariants**: Fully preserved — `TerminalSessionManager`, single active `<TerminalViewport>`, single WebGL context, binary PTY channel, `spawn_blocking` on all Rust commands, and single-source-of-truth shortcuts/persistence are untouched.

## Risks / Trade-offs

- **[Risk] Truncated full-file diff hides changes near EOF and under-reports `+N / -M`** → Mitigation: Use a generous 2 MB / 25,000-line full-file cap, clearly message truncation ("Large file — showing only the first lines."), and provide an inline `"Show changes only"` button in the banner to jump straight back to compact hunks.
- **[Risk] Toggling full-file on an already-fetched compact diff briefly displays mismatched button/banner state if request fails or cancels** → Mitigation: Track `renderedFullFile` alongside `diffResult` (or include mode on the response wrapper in `GitPanel`), and revert `fullFile` (or show error cleanly) if the request fails; guard stale responses with cancellation flags as already done.
- **[Risk] Wrapped lines above the scroll anchor shift slightly after initial jump** → Mitigation: Existing `scrollDelta` compensation in `GitDiffView`'s `useLayoutEffect` already adjusts `scrollTop` when measured heights above `currentScrollTop` differ from estimates, keeping the anchored line steady.
