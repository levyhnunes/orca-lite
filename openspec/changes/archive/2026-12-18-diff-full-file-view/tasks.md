# Tasks

## 1. Backend Full-File Diff Streaming & Caps (`src-tauri/src/git.rs`)

- [x] 1.1 Introduce `DiffLimits` (`COMPACT_DIFF_LIMITS`: 256 KB / 4,000 lines; `FULL_FILE_DIFF_LIMITS`: 2 MB / 25,000 lines) and `FULL_FILE_UNIFIED_CONTEXT` (`--unified=9999999`), updating `parse_diff_reader`, `run_git_diff_bounded`, and `synthesize_untracked_diff` to accept `DiffLimits`, and add Rust unit tests covering compact vs. full-file caps and early truncation (verify with `cargo test --manifest-path src-tauri/Cargo.toml`)
- [x] 1.2 Add optional `full_file: Option<bool>` parameter to `git_working_diff` and `git_commit_diff` Tauri commands so `full_file == Some(true)` streams with full context and full-file limits while defaulting to compact `--unified=3`, and add a Rust integration unit test against a temp Git repo verifying compact vs. full-file output for both working-tree and commit diffs (verify with `cargo test --manifest-path src-tauri/Cargo.toml`)

## 2. IPC Wrapper & Byte-Bounded Cache (`src/lib/tauri.ts`, `src/components/GitPanel.tsx`)

- [x] 2.1 Add optional `fullFile?: boolean` to `gitWorkingDiff` and `gitCommitDiff` in `src/lib/tauri.ts` (verify types compile with `pnpm build`)
- [x] 2.2 Upgrade `LruCache` in `src/components/GitPanel.tsx` to enforce both `maxEntries` (40) and `maxBytes` (4 MB UTF-16 budget, skipping entries larger than `maxBytes`), include the diff mode (`compact` vs `full`) in `commitDiffCache` keys, and verify compact and full-file entries never collide
- [x] 2.3 Manage per-file `fullFile` state in `GitPanelContent`, automatically resetting to `false` whenever the active file, selected commit, or active tab changes, and distinguish same-file mode reloads from new-file loads so the current diff stays visible while reloading (verify via `pnpm build` and manual check across Changes and History)

## 3. Diff Parser & High-Performance Viewer (`src/lib/gitDiff.ts`, `src/components/GitDiffView.tsx`)

- [x] 3.1 Extend `parseUnifiedDiff` in `src/lib/gitDiff.ts` with an option to elide the leading `@@ -1,N +1,M @@` hunk header row when full-file mode renders a single hunk starting at line 1 (verify line numbers start cleanly at line 1 in full-file mode)
- [x] 3.2 Optimize variable-height virtualization in `src/components/GitDiffView.tsx` by precomputing `visualLengths: Int32Array` once per diff and maintaining `heights`/`offsets: Int32Array` with incremental prefix-sum updates starting at `minChangedIdx` during `useLayoutEffect` measurement (verify smooth scrolling on large files with zero full-list string rescans)
- [x] 3.3 Add the contextual "Full file" toggle button to the `GitDiffView` header bar (hidden for binary files and non-truncated `added`/`untracked`/`deleted` files; subtle inline spinner while reloading the same file), update the truncation banner copy in full-file mode with a quick `"Show changes only"` fallback button, and implement scroll anchoring on mode toggle (keep visible line or jump to first `+`/`-` line with ~5 lines headroom; reset to top when switching files) (verify interactively in Changes and History)

## 4. Final Verification

- [x] 4.1 Run `pnpm build`, `cargo test --manifest-path src-tauri/Cargo.toml`, and `cargo build --manifest-path src-tauri/Cargo.toml` and confirm all pass with 0 errors and 0 warnings
