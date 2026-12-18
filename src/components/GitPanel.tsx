import {
  memo,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
} from "react";
import {
  Check,
  CheckCircle2,
  Copy,
  GitBranch,
  GitCommitHorizontal,
  History,
  Loader2,
  RefreshCw,
  X,
} from "lucide-react";
import { formatAbsoluteTime, formatRelativeTime } from "../lib/gitDiff";
import { formatTooltip } from "../lib/shortcuts";
import {
  gitCommitDiff,
  gitCommitFiles,
  gitCommitHistory,
  gitPendingChanges,
  gitWorkingDiff,
} from "../lib/tauri";
import { useAppStore } from "../store/useAppStore";
import type {
  GitCommitDetail,
  GitCommitSummary,
  GitDiffResult,
  GitFileChange,
} from "../types";
import { GitDiffView, GitFileList } from "./GitDiffView";

type GitPanelTab = "changes" | "history";

const COMMITS_PAGE_SIZE = 50;

class LruCache<K, V> {
  private map = new Map<K, { value: V; bytes: number }>();
  private totalBytes = 0;

  constructor(
    private readonly maxEntries: number,
    private readonly maxBytes = Number.POSITIVE_INFINITY,
    private readonly sizeOf?: (value: V) => number,
  ) {}

  get(key: K): V | undefined {
    const entry = this.map.get(key);
    if (entry === undefined) return undefined;
    this.map.delete(key);
    this.map.set(key, entry);
    return entry.value;
  }

  set(key: K, value: V): void {
    const bytes = this.sizeOf ? Math.max(0, this.sizeOf(value)) : 0;
    const existing = this.map.get(key);
    if (existing !== undefined) {
      this.totalBytes -= existing.bytes;
      this.map.delete(key);
    }

    if (bytes > this.maxBytes) {
      return;
    }

    while (
      this.map.size >= this.maxEntries ||
      this.totalBytes + bytes > this.maxBytes
    ) {
      const oldest = this.map.entries().next().value;
      if (oldest === undefined) break;
      const [oldestKey, oldestEntry] = oldest;
      this.map.delete(oldestKey);
      this.totalBytes -= oldestEntry.bytes;
    }

    this.map.set(key, { value, bytes });
    this.totalBytes += bytes;
  }
}

const COMMIT_DIFF_CACHE_MAX_BYTES = 4 * 1024 * 1024;

// Immutable commit data survives workspace switches, refreshes, and panel toggles
// while staying strictly bounded in entry count and RAM.
const commitDetailCache = new LruCache<string, GitCommitDetail>(40);
const commitDiffCache = new LruCache<string, GitDiffResult>(
  40,
  COMMIT_DIFF_CACHE_MAX_BYTES,
  (result) => result.diff.length * 2,
);

interface LoadedDiff {
  identity: string;
  fullFile: boolean;
  result: GitDiffResult;
}

function pluralizeFiles(count: number): string {
  return count === 1 ? "1 changed file" : `${count} changed files`;
}

interface CommitRowProps {
  commit: GitCommitSummary;
  isSelected: boolean;
  isFocused: boolean;
  onSelect: (hash: string) => void;
}

const CommitRow = memo(function CommitRow({
  commit,
  isSelected,
  isFocused,
  onSelect,
}: CommitRowProps) {
  const { relativeTime, tooltip } = useMemo(
    () => ({
      relativeTime: formatRelativeTime(commit.timestamp),
      tooltip: `${commit.subject}\n${commit.author} • ${formatAbsoluteTime(commit.timestamp)}`,
    }),
    [commit.author, commit.subject, commit.timestamp],
  );

  return (
    <button
      type="button"
      data-selected={isSelected || undefined}
      onClick={() => onSelect(commit.hash)}
      title={tooltip}
      className={`flex w-full flex-col gap-0.5 border-b border-line-subtle/60 px-2.5 py-1.5 text-left transition-colors ${
        isSelected
          ? isFocused
            ? "bg-list-active text-list-active-fg"
            : "bg-surface-hover text-fg"
          : "text-fg-secondary hover:bg-surface-hover hover:text-fg"
      }`}
    >
      <span className="line-clamp-2 text-[12px] font-medium leading-snug">
        {commit.subject}
      </span>
      <span
        className={`flex items-center gap-1 truncate text-[10.5px] ${
          isSelected && isFocused ? "text-list-active-fg/75" : "text-fg-muted"
        }`}
      >
        <span className="truncate">{commit.author}</span>
        <span>•</span>
        <span className="shrink-0">{relativeTime}</span>
      </span>
    </button>
  );
});

interface GitPanelContentProps {
  workspacePath: string;
  branchName: string | null;
  activeTab: GitPanelTab;
  onChangeTab: (tab: GitPanelTab) => void;
  onRefreshRepo: () => void;
  onClose: () => void;
}

const GitPanelContent = memo(function GitPanelContent({
  workspacePath,
  branchName,
  activeTab,
  onChangeTab,
  onRefreshRepo,
  onClose,
}: GitPanelContentProps) {
  const keybindings = useAppStore((s) => s.keybindings);
  // Pending changes state
  const [pendingFiles, setPendingFiles] = useState<GitFileChange[]>([]);
  const [pendingLoading, setPendingLoading] = useState(true);
  const [pendingError, setPendingError] = useState<string | null>(null);
  const [selectedPendingPath, setSelectedPendingPath] = useState<string | null>(
    null,
  );

  // History state
  const [commits, setCommits] = useState<GitCommitSummary[]>([]);
  const [commitsHasMore, setCommitsHasMore] = useState(false);
  const [commitsLoading, setCommitsLoading] = useState(false);
  const [commitsLoadingMore, setCommitsLoadingMore] = useState(false);
  const [commitsLoaded, setCommitsLoaded] = useState(false);
  const [commitsError, setCommitsError] = useState<string | null>(null);

  const [selectedCommitHash, setSelectedCommitHash] = useState<string | null>(
    null,
  );
  const [commitDetail, setCommitDetail] = useState<GitCommitDetail | null>(
    null,
  );
  const [commitDetailLoading, setCommitDetailLoading] = useState(false);
  const [commitDetailError, setCommitDetailError] = useState<string | null>(
    null,
  );
  const [selectedCommitFilePath, setSelectedCommitFilePath] = useState<
    string | null
  >(null);

  // Shared diff state for whichever tab is active
  const [loadedDiff, setLoadedDiff] = useState<LoadedDiff | null>(null);
  const [diffLoading, setDiffLoading] = useState(false);
  const [diffError, setDiffError] = useState<string | null>(null);
  const [trackedDiffIdentity, setTrackedDiffIdentity] = useState<string | null>(
    null,
  );
  const [fullFile, setFullFile] = useState(false);

  const [copiedHash, setCopiedHash] = useState<string | null>(null);
  const [refreshTick, setRefreshTick] = useState(0);
  const [historyFocus, setHistoryFocus] = useState<"commits" | "files">(
    "commits",
  );
  const historyLoadMoreRef = useRef(0);
  const asideRef = useRef<HTMLElement | null>(null);
  const commitsListRef = useRef<HTMLDivElement | null>(null);

  // Focus the panel on mount so arrow keys and Escape work immediately after toggling Source Control.
  useEffect(() => {
    asideRef.current?.focus({ preventScroll: true });
  }, []);

  // Keep the selected commit visible when navigating with arrow keys
  useEffect(() => {
    if (activeTab !== "history" || !selectedCommitHash) return;
    commitsListRef.current
      ?.querySelector<HTMLElement>('[data-selected="true"]')
      ?.scrollIntoView({ block: "nearest" });
  }, [activeTab, selectedCommitHash]);

  // Load pending changes on mount & manual refresh
  useEffect(() => {
    let cancelled = false;
    setPendingLoading(true);
    setPendingError(null);

    gitPendingChanges(workspacePath)
      .then((files) => {
        if (cancelled) return;
        setPendingFiles(files);
        setSelectedPendingPath((prev) =>
          prev && files.some((f) => f.path === prev)
            ? prev
            : (files[0]?.path ?? null),
        );
      })
      .catch((err) => {
        if (cancelled) return;
        setPendingFiles([]);
        setSelectedPendingPath(null);
        setPendingError(String(err));
      })
      .finally(() => {
        if (!cancelled) setPendingLoading(false);
      });

    return () => {
      cancelled = true;
    };
  }, [workspacePath, refreshTick]);

  // Lazy-load commit history when viewing the History tab
  useEffect(() => {
    if (activeTab !== "history" || commitsLoaded) return;

    let cancelled = false;
    historyLoadMoreRef.current++;
    setCommitsLoading(true);
    setCommitsError(null);

    gitCommitHistory({
      repoPath: workspacePath,
      limit: COMMITS_PAGE_SIZE,
      skip: 0,
    })
      .then((page) => {
        if (cancelled) return;
        setCommits(page.commits);
        setCommitsHasMore(page.hasMore);
        setCommitsLoaded(true);
        setSelectedCommitHash((prev) =>
          prev && page.commits.some((c) => c.hash === prev)
            ? prev
            : (page.commits[0]?.hash ?? null),
        );
      })
      .catch((err) => {
        if (cancelled) return;
        setCommits([]);
        setCommitsHasMore(false);
        setCommitsError(String(err));
      })
      .finally(() => {
        if (!cancelled) setCommitsLoading(false);
      });

    return () => {
      cancelled = true;
    };
  }, [activeTab, commitsLoaded, workspacePath]);

  const selectedCommit = useMemo(
    () => commits.find((c) => c.hash === selectedCommitHash) ?? null,
    [commits, selectedCommitHash],
  );

  // Load changed files for selected commit (with LRU cache)
  useEffect(() => {
    if (activeTab !== "history" || !selectedCommitHash) {
      if (!selectedCommitHash) {
        setCommitDetail(null);
        setSelectedCommitFilePath(null);
        setCommitDetailError(null);
      }
      return;
    }

    const cacheKey = `${workspacePath}:${selectedCommitHash}`;
    const cached = commitDetailCache.get(cacheKey);
    if (cached) {
      setCommitDetail(cached);
      setCommitDetailError(null);
      setCommitDetailLoading(false);
      setSelectedCommitFilePath((prev) =>
        prev && cached.files.some((f) => f.path === prev)
          ? prev
          : (cached.files[0]?.path ?? null),
      );
      return;
    }

    let cancelled = false;
    setCommitDetailLoading(true);
    setCommitDetailError(null);

    gitCommitFiles(workspacePath, selectedCommitHash)
      .then((detail) => {
        if (cancelled) return;
        commitDetailCache.set(cacheKey, detail);
        setCommitDetail(detail);
        setSelectedCommitFilePath(detail.files[0]?.path ?? null);
      })
      .catch((err) => {
        if (cancelled) return;
        setCommitDetail(null);
        setSelectedCommitFilePath(null);
        setCommitDetailError(String(err));
      })
      .finally(() => {
        if (!cancelled) setCommitDetailLoading(false);
      });

    return () => {
      cancelled = true;
    };
  }, [activeTab, workspacePath, selectedCommitHash]);

  const selectedPendingFile = useMemo(
    () => pendingFiles.find((f) => f.path === selectedPendingPath) ?? null,
    [pendingFiles, selectedPendingPath],
  );

  const selectedCommitFile = useMemo(
    () =>
      commitDetail?.files.find((f) => f.path === selectedCommitFilePath) ??
      null,
    [commitDetail, selectedCommitFilePath],
  );

  const activeFile =
    activeTab === "changes" ? selectedPendingFile : selectedCommitFile;

  const activeFileIdentity = activeFile
    ? activeTab === "history"
      ? selectedCommitHash
        ? `history:${selectedCommitHash}:${activeFile.path}`
        : null
      : `changes:${activeFile.path}`
    : null;

  // Synchronously reset to compact mode whenever navigating to a different file, commit, or tab
  if (trackedDiffIdentity !== activeFileIdentity) {
    setTrackedDiffIdentity(activeFileIdentity);
    if (fullFile) {
      setFullFile(false);
    }
  }

  // Single unified diff loader for whichever tab/file is currently active.
  // Pending diffs re-run automatically when refresh updates `pendingFiles` (fresh file objects).
  useEffect(() => {
    if (
      !activeFile ||
      !activeFileIdentity ||
      (activeTab === "history" && !selectedCommitHash)
    ) {
      setLoadedDiff(null);
      setDiffError(null);
      setDiffLoading(false);
      return;
    }

    const identity = activeFileIdentity;
    const mode = fullFile;

    if (activeTab === "history" && selectedCommitHash) {
      const cacheKey = `${workspacePath}:${selectedCommitHash}:${activeFile.path}:${mode ? "full" : "compact"}`;
      const cached = commitDiffCache.get(cacheKey);
      if (cached) {
        setLoadedDiff({ identity, fullFile: mode, result: cached });
        setDiffError(null);
        setDiffLoading(false);
        return;
      }

      let cancelled = false;
      setDiffLoading(true);
      setDiffError(null);

      gitCommitDiff({
        repoPath: workspacePath,
        commitHash: selectedCommitHash,
        filePath: activeFile.path,
        oldPath: activeFile.oldPath,
        fullFile: mode,
      })
        .then((result) => {
          if (cancelled) return;
          commitDiffCache.set(cacheKey, result);
          setLoadedDiff({ identity, fullFile: mode, result });
        })
        .catch((err) => {
          if (cancelled) return;
          setLoadedDiff(null);
          setDiffError(String(err));
        })
        .finally(() => {
          if (!cancelled) setDiffLoading(false);
        });

      return () => {
        cancelled = true;
      };
    }

    let cancelled = false;
    setDiffLoading(true);
    setDiffError(null);

    gitWorkingDiff({
      repoPath: workspacePath,
      filePath: activeFile.path,
      status: activeFile.status,
      oldPath: activeFile.oldPath,
      fullFile: mode,
    })
      .then((result) => {
        if (cancelled) return;
        setLoadedDiff({ identity, fullFile: mode, result });
      })
      .catch((err) => {
        if (cancelled) return;
        setLoadedDiff(null);
        setDiffError(String(err));
      })
      .finally(() => {
        if (!cancelled) setDiffLoading(false);
      });

    return () => {
      cancelled = true;
    };
  }, [
    activeTab,
    workspacePath,
    activeFile,
    activeFileIdentity,
    selectedCommitHash,
    fullFile,
  ]);

  const handleToggleFullFile = useCallback((nextFullFile: boolean) => {
    setFullFile(nextFullFile);
  }, []);

  const displayedDiff =
    loadedDiff && loadedDiff.identity === activeFileIdentity
      ? loadedDiff
      : null;
  const isInitialDiffLoading = diffLoading && displayedDiff === null;
  const isReloadingDiffMode = diffLoading && displayedDiff !== null;

  const handleRefresh = useCallback(() => {
    setCommitsLoaded(false);
    setRefreshTick((t) => t + 1);
    onRefreshRepo();
  }, [onRefreshRepo]);

  const handleLoadMoreCommits = useCallback(() => {
    if (commitsLoadingMore || !commitsHasMore) return;
    const reqId = ++historyLoadMoreRef.current;
    setCommitsLoadingMore(true);

    gitCommitHistory({
      repoPath: workspacePath,
      limit: COMMITS_PAGE_SIZE,
      skip: commits.length,
    })
      .then((page) => {
        if (historyLoadMoreRef.current !== reqId) return;
        setCommits((prev) => [...prev, ...page.commits]);
        setCommitsHasMore(page.hasMore);
      })
      .catch((err) => {
        if (historyLoadMoreRef.current !== reqId) return;
        setCommitsError(String(err));
      })
      .finally(() => {
        if (historyLoadMoreRef.current === reqId) {
          setCommitsLoadingMore(false);
        }
      });
  }, [commits.length, commitsHasMore, commitsLoadingMore, workspacePath]);

  const handleCopyHash = useCallback((hash: string) => {
    navigator.clipboard
      ?.writeText(hash)
      .then(() => {
        setCopiedHash(hash);
        window.setTimeout(() => {
          setCopiedHash((cur) => (cur === hash ? null : cur));
        }, 1600);
      })
      .catch(() => {});
  }, []);

  const handleSelectPendingFile = useCallback((file: GitFileChange) => {
    setSelectedPendingPath(file.path);
  }, []);

  const handleSelectCommit = useCallback((hash: string) => {
    setHistoryFocus("commits");
    setSelectedCommitHash(hash);
  }, []);

  const handleSelectCommitFile = useCallback((file: GitFileChange) => {
    setHistoryFocus("files");
    setSelectedCommitFilePath(file.path);
  }, []);

  const handleKeyDown = useCallback(
    (e: ReactKeyboardEvent<HTMLElement>) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        onClose();
        return;
      }

      if (e.metaKey || e.ctrlKey || e.altKey || e.shiftKey) return;

      const target = e.target as HTMLElement | null;
      if (
        target &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.tagName === "SELECT")
      ) {
        return;
      }

      const isUp = e.key === "ArrowUp";
      const isDown = e.key === "ArrowDown";
      const isLeft = e.key === "ArrowLeft";
      const isRight = e.key === "ArrowRight";
      if (!isUp && !isDown && !isLeft && !isRight) return;

      e.preventDefault();
      e.stopPropagation();

      if (document.activeElement !== asideRef.current) {
        asideRef.current?.focus({ preventScroll: true });
      }

      if (activeTab === "changes") {
        if (isRight) {
          setHistoryFocus("commits");
          onChangeTab("history");
          return;
        }
        if (isLeft || pendingFiles.length === 0) return;

        const delta = isUp ? -1 : 1;
        const curIdx = pendingFiles.findIndex(
          (f) => f.path === selectedPendingPath,
        );
        const nextIdx =
          curIdx === -1
            ? 0
            : Math.max(0, Math.min(pendingFiles.length - 1, curIdx + delta));
        setSelectedPendingPath(pendingFiles[nextIdx].path);
        return;
      }

      const commitFiles = commitDetail?.files ?? [];

      if (isRight) {
        if (historyFocus === "commits" && commitFiles.length > 0) {
          setHistoryFocus("files");
          if (
            !selectedCommitFilePath ||
            !commitFiles.some((f) => f.path === selectedCommitFilePath)
          ) {
            setSelectedCommitFilePath(commitFiles[0].path);
          }
        }
        return;
      }

      if (isLeft) {
        if (historyFocus === "files" && commits.length > 0) {
          setHistoryFocus("commits");
        } else {
          onChangeTab("changes");
        }
        return;
      }

      const delta = isUp ? -1 : 1;
      if (historyFocus === "files" && commitFiles.length > 0) {
        const curIdx = commitFiles.findIndex(
          (f) => f.path === selectedCommitFilePath,
        );
        const nextIdx =
          curIdx === -1
            ? 0
            : Math.max(0, Math.min(commitFiles.length - 1, curIdx + delta));
        setSelectedCommitFilePath(commitFiles[nextIdx].path);
      } else if (commits.length > 0) {
        setHistoryFocus("commits");
        const curIdx = commits.findIndex((c) => c.hash === selectedCommitHash);
        const nextIdx =
          curIdx === -1
            ? 0
            : Math.max(0, Math.min(commits.length - 1, curIdx + delta));
        setSelectedCommitHash(commits[nextIdx].hash);
      }
    },
    [
      activeTab,
      commitDetail?.files,
      commits,
      historyFocus,
      onChangeTab,
      onClose,
      pendingFiles,
      selectedCommitFilePath,
      selectedCommitHash,
      selectedPendingPath,
    ],
  );

  const isRefreshing =
    pendingLoading || (activeTab === "history" && commitsLoading);

  return (
    <aside
      ref={asideRef}
      tabIndex={-1}
      onKeyDown={handleKeyDown}
      className="@container relative flex h-full min-w-0 flex-1 flex-col bg-surface outline-none"
    >
      {/* Panel header: VS Code Panel-style underlined tabs + actions */}
      <div className="flex h-[35px] shrink-0 select-none items-stretch justify-between gap-2 border-b border-line-subtle bg-header px-2">
        <div className="flex items-stretch gap-3 pl-1">
          <button
            type="button"
            onClick={() => onChangeTab("changes")}
            className={`relative inline-flex items-center gap-1.5 border-b-[2px] text-[11px] font-medium uppercase tracking-[0.04em] transition-colors ${
              activeTab === "changes"
                ? "border-accent text-fg"
                : "border-transparent text-fg-muted hover:text-fg"
            }`}
          >
            <span>Changes</span>
            <span
              className={`rounded-full px-1.5 py-px font-mono text-[10px] leading-tight ${
                activeTab === "changes" && pendingFiles.length > 0
                  ? "bg-accent text-accent-fg"
                  : "bg-badge text-fg-muted"
              }`}
            >
              {pendingFiles.length}
            </span>
          </button>

          <button
            type="button"
            onClick={() => onChangeTab("history")}
            className={`relative inline-flex items-center gap-1.5 border-b-[2px] text-[11px] font-medium uppercase tracking-[0.04em] transition-colors ${
              activeTab === "history"
                ? "border-accent text-fg"
                : "border-transparent text-fg-muted hover:text-fg"
            }`}
          >
            <History className="h-3 w-3" />
            <span>History</span>
          </button>
        </div>

        <div className="flex items-center gap-0.5">
          {branchName && (
            <span
              title={branchName}
              className="hidden max-w-[140px] items-center gap-1 truncate pr-1.5 font-mono text-[11px] text-fg-muted lg:inline-flex"
            >
              <GitBranch className="h-3 w-3 shrink-0" />
              <span className="truncate">{branchName}</span>
            </span>
          )}
          <button
            type="button"
            onClick={handleRefresh}
            title="Refresh changes and history"
            className="flex h-6 w-6 items-center justify-center rounded-[3px] text-fg-muted transition hover:bg-surface-hover hover:text-fg"
          >
            <RefreshCw
              className={`h-3.5 w-3.5 ${isRefreshing ? "animate-spin" : ""}`}
            />
          </button>
          <button
            type="button"
            onClick={() => {
              useAppStore.getState().showShortcutHint("toggleGitPanel");
              onClose();
            }}
            title={formatTooltip(
              "Close Source Control view",
              "toggleGitPanel",
              keybindings,
            )}
            className="flex h-6 w-6 items-center justify-center rounded-[3px] text-fg-muted transition hover:bg-surface-hover hover:text-fg"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        </div>
      </div>

      {/* Body: active tab's left column(s) + single shared DiffViewer */}
      <div className="flex min-h-0 flex-1 overflow-hidden">
        {activeTab === "changes" ? (
          <div className="flex w-72 shrink-0 flex-col border-r border-line-subtle bg-sidebar">
            <div className="flex h-[26px] shrink-0 items-center justify-between border-b border-line-subtle px-2.5 text-[10.5px] font-semibold uppercase tracking-[0.04em] text-fg-muted">
              <span>
                {pendingLoading
                  ? "Loading..."
                  : pluralizeFiles(pendingFiles.length)}
              </span>
            </div>

            {pendingError ? (
              <div className="p-3 text-xs text-danger-text">{pendingError}</div>
            ) : !pendingLoading && pendingFiles.length === 0 ? (
              <div className="flex flex-1 flex-col items-center justify-center gap-2 p-4 text-center text-xs text-fg-muted">
                <CheckCircle2 className="h-6 w-6 text-emerald-500/70" />
                <span className="font-medium text-fg-secondary">
                  Clean working tree
                </span>
                <span className="text-[11px]">
                  No pending changes on this branch.
                </span>
              </div>
            ) : (
              <GitFileList
                files={pendingFiles}
                selectedPath={selectedPendingPath}
                onSelect={handleSelectPendingFile}
              />
            )}
          </div>
        ) : (
          /* Commits + Commit files: stacked below 660px container width, side-by-side above (zero JS re-render on drag) */
          <div className="flex w-56 shrink-0 flex-col overflow-hidden border-r border-line-subtle bg-sidebar @[660px]:w-auto @[660px]:flex-row @[660px]:border-r-0">
            {/* Column 1: Commits list */}
            <div className="flex min-h-0 flex-1 flex-col border-b border-line-subtle @[660px]:w-64 @[660px]:flex-none @[660px]:border-r @[660px]:border-b-0">
              <div className="flex h-[26px] shrink-0 items-center justify-between border-b border-line-subtle px-2.5 text-[10.5px] font-semibold uppercase tracking-[0.04em] text-fg-muted">
                <span>Commits</span>
                {commits.length > 0 && (
                  <span className="font-mono text-[10px]">
                    {commits.length}
                    {commitsHasMore ? "+" : ""}
                  </span>
                )}
              </div>

              {commitsLoading ? (
                <div className="flex flex-1 items-center justify-center gap-2 text-xs text-fg-muted">
                  <Loader2 className="h-4 w-4 animate-spin" />
                  <span>Loading...</span>
                </div>
              ) : commitsError ? (
                <div className="p-3 text-xs text-danger-text">
                  {commitsError}
                </div>
              ) : commits.length === 0 ? (
                <div className="flex flex-1 items-center justify-center p-4 text-center text-xs text-fg-muted">
                  No commits found on this branch.
                </div>
              ) : (
                <div ref={commitsListRef} className="min-h-0 flex-1 overflow-y-auto">
                  {commits.map((commit) => (
                    <CommitRow
                      key={commit.hash}
                      commit={commit}
                      isSelected={commit.hash === selectedCommitHash}
                      isFocused={historyFocus === "commits"}
                      onSelect={handleSelectCommit}
                    />
                  ))}

                  {commitsHasMore && (
                    <div className="p-2">
                      <button
                        type="button"
                        disabled={commitsLoadingMore}
                        onClick={handleLoadMoreCommits}
                        className="flex w-full items-center justify-center gap-1.5 rounded-[2px] border border-line bg-surface px-2 py-1.5 text-[11px] font-medium text-fg-secondary transition hover:bg-surface-hover hover:text-fg disabled:opacity-50"
                      >
                        {commitsLoadingMore && (
                          <Loader2 className="h-3 w-3 animate-spin" />
                        )}
                        <span>Load more commits</span>
                      </button>
                    </div>
                  )}
                </div>
              )}
            </div>

            {/* Column 2: Selected commit header + changed files */}
            <div className="flex min-h-0 flex-1 flex-col @[660px]:w-64 @[660px]:flex-none @[660px]:border-r @[660px]:border-line-subtle">
              {selectedCommit ? (
                <>
                  <div className="shrink-0 border-b border-line-subtle bg-header/70 px-2.5 py-2">
                    <div className="flex items-center justify-between gap-1.5 text-[11px]">
                      <span
                        className="truncate font-medium text-fg-secondary"
                        title={selectedCommit.author}
                      >
                        {selectedCommit.author}
                      </span>
                      <button
                        type="button"
                        onClick={() => handleCopyHash(selectedCommit.hash)}
                        title={`Copy full hash (${selectedCommit.hash})`}
                        className="inline-flex shrink-0 items-center gap-1 rounded bg-badge px-1.5 py-0.5 font-mono text-[10.5px] text-fg-secondary transition hover:bg-surface-hover hover:text-fg"
                      >
                        <GitCommitHorizontal className="h-3 w-3 text-fg-muted" />
                        <span>{selectedCommit.shortHash}</span>
                        {copiedHash === selectedCommit.hash ? (
                          <Check className="h-2.5 w-2.5 text-emerald-500" />
                        ) : (
                          <Copy className="h-2.5 w-2.5 text-fg-muted" />
                        )}
                      </button>
                    </div>

                    {commitDetail?.body && (
                      <p className="mt-1.5 max-h-16 overflow-y-auto whitespace-pre-wrap text-[11px] leading-snug text-fg-muted">
                        {commitDetail.body}
                      </p>
                    )}

                    <div className="mt-1.5 text-[10.5px] text-fg-muted">
                      {commitDetailLoading
                        ? "Loading files..."
                        : pluralizeFiles(commitDetail?.files.length ?? 0)}
                    </div>
                  </div>

                  {commitDetailLoading ? (
                    <div className="flex flex-1 items-center justify-center gap-2 text-xs text-fg-muted">
                      <Loader2 className="h-4 w-4 animate-spin" />
                    </div>
                  ) : commitDetailError ? (
                    <div className="p-3 text-xs text-danger-text">
                      {commitDetailError}
                    </div>
                  ) : (
                    <GitFileList
                      files={commitDetail?.files ?? []}
                      selectedPath={selectedCommitFilePath}
                      isFocused={historyFocus === "files"}
                      onSelect={handleSelectCommitFile}
                    />
                  )}
                </>
              ) : (
                <div className="flex flex-1 items-center justify-center p-4 text-center text-xs text-fg-muted">
                  Select a commit.
                </div>
              )}
            </div>
          </div>
        )}

        {/* Shared Diff column */}
        <div className="min-w-0 flex-1">
          <GitDiffView
            file={activeFile}
            diffResult={displayedDiff?.result ?? null}
            fullFile={fullFile}
            renderedFullFile={displayedDiff?.fullFile ?? false}
            loading={isInitialDiffLoading}
            reloadingMode={isReloadingDiffMode}
            error={diffError}
            onToggleFullFile={handleToggleFullFile}
          />
        </div>
      </div>
    </aside>
  );
});

interface GitPanelProps {
  workspacePath: string;
  branchName: string | null;
  onRefreshRepo: () => void;
  onClose: () => void;
}

export const GitPanel = memo(function GitPanel({
  workspacePath,
  branchName,
  onRefreshRepo,
  onClose,
}: GitPanelProps) {
  const [activeTab, setActiveTab] = useState<GitPanelTab>("changes");

  return (
    <GitPanelContent
      key={workspacePath}
      workspacePath={workspacePath}
      branchName={branchName}
      activeTab={activeTab}
      onChangeTab={setActiveTab}
      onRefreshRepo={onRefreshRepo}
      onClose={onClose}
    />
  );
});
