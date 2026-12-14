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
  Maximize2,
  Minimize2,
  RefreshCw,
  X,
} from "lucide-react";
import { formatAbsoluteTime, formatRelativeTime } from "../lib/gitDiff";
import {
  gitCommitDiff,
  gitCommitFiles,
  gitCommitHistory,
  gitPendingChanges,
  gitWorkingDiff,
} from "../lib/tauri";
import { useHorizontalResize } from "../lib/useHorizontalResize";
import type {
  GitCommitDetail,
  GitCommitSummary,
  GitDiffResult,
  GitFileChange,
} from "../types";
import { GitDiffView, GitFileList } from "./GitDiffView";

type GitPanelTab = "changes" | "history";

const COMMITS_PAGE_SIZE = 50;
const MIN_PANEL_WIDTH = 400;

class LruCache<K, V> {
  private map = new Map<K, V>();
  constructor(private readonly maxEntries: number) {}

  get(key: K): V | undefined {
    const value = this.map.get(key);
    if (value === undefined) return undefined;
    this.map.delete(key);
    this.map.set(key, value);
    return value;
  }

  set(key: K, value: V): void {
    if (this.map.has(key)) {
      this.map.delete(key);
    } else if (this.map.size >= this.maxEntries) {
      const oldest = this.map.keys().next().value;
      if (oldest !== undefined) this.map.delete(oldest);
    }
    this.map.set(key, value);
  }
}

// Immutable commit data survives workspace switches, refreshes, and panel toggles
// while staying strictly bounded in memory.
const commitDetailCache = new LruCache<string, GitCommitDetail>(40);
const commitDiffCache = new LruCache<string, GitDiffResult>(40);

function pluralizeFiles(count: number): string {
  return count === 1 ? "1 arquivo alterado" : `${count} arquivos alterados`;
}

interface CommitRowProps {
  commit: GitCommitSummary;
  isSelected: boolean;
  onSelect: (hash: string) => void;
}

const CommitRow = memo(function CommitRow({
  commit,
  isSelected,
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
      onClick={() => onSelect(commit.hash)}
      title={tooltip}
      className={`flex w-full flex-col gap-1 border-b border-line-subtle/60 px-2.5 py-2 text-left transition ${
        isSelected
          ? "bg-accent-soft text-fg"
          : "text-fg-secondary hover:bg-surface-hover hover:text-fg"
      }`}
    >
      <span className="line-clamp-2 text-xs font-medium leading-snug">
        {commit.subject}
      </span>
      <span className="flex items-center gap-1 truncate text-[10.5px] text-fg-muted">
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
  expanded: boolean;
  onToggleExpand: () => void;
  onRefreshRepo: () => void;
  onClose: () => void;
}

const GitPanelContent = memo(function GitPanelContent({
  workspacePath,
  branchName,
  activeTab,
  onChangeTab,
  expanded,
  onToggleExpand,
  onRefreshRepo,
  onClose,
}: GitPanelContentProps) {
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
  const [diffResult, setDiffResult] = useState<GitDiffResult | null>(null);
  const [diffLoading, setDiffLoading] = useState(false);
  const [diffError, setDiffError] = useState<string | null>(null);

  const [copiedHash, setCopiedHash] = useState<string | null>(null);
  const [refreshTick, setRefreshTick] = useState(0);
  const historyLoadMoreRef = useRef(0);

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

  // Single unified diff loader for whichever tab/file is currently active.
  // Pending diffs re-run automatically when refresh updates `pendingFiles` (fresh file objects).
  useEffect(() => {
    if (!activeFile || (activeTab === "history" && !selectedCommitHash)) {
      setDiffResult(null);
      setDiffError(null);
      setDiffLoading(false);
      return;
    }

    if (activeTab === "history" && selectedCommitHash) {
      const cacheKey = `${workspacePath}:${selectedCommitHash}:${activeFile.path}`;
      const cached = commitDiffCache.get(cacheKey);
      if (cached) {
        setDiffResult(cached);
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
      })
        .then((result) => {
          if (cancelled) return;
          commitDiffCache.set(cacheKey, result);
          setDiffResult(result);
        })
        .catch((err) => {
          if (cancelled) return;
          setDiffResult(null);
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
    })
      .then((result) => {
        if (cancelled) return;
        setDiffResult(result);
      })
      .catch((err) => {
        if (cancelled) return;
        setDiffResult(null);
        setDiffError(String(err));
      })
      .finally(() => {
        if (!cancelled) setDiffLoading(false);
      });

    return () => {
      cancelled = true;
    };
  }, [activeTab, workspacePath, activeFile, selectedCommitHash]);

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

  const handleSelectCommitFile = useCallback((file: GitFileChange) => {
    setSelectedCommitFilePath(file.path);
  }, []);

  const isRefreshing =
    pendingLoading || (activeTab === "history" && commitsLoading);

  return (
    <>
      {/* Panel header: GitHub Desktop-style tabs + actions */}
      <div className="flex h-10 shrink-0 select-none items-center justify-between gap-2 border-b border-line-subtle bg-header px-2.5">
        <div className="flex items-center gap-1">
          <button
            type="button"
            onClick={() => onChangeTab("changes")}
            className={`inline-flex items-center gap-1.5 rounded-md px-2.5 py-1 text-xs font-medium transition ${
              activeTab === "changes"
                ? "bg-accent-soft text-accent-text ring-1 ring-inset ring-accent-ring"
                : "text-fg-muted hover:bg-surface-hover hover:text-fg"
            }`}
          >
            <span>Alterações</span>
            <span
              className={`rounded-full px-1.5 py-px font-mono text-[10px] ${
                activeTab === "changes"
                  ? "bg-accent/20 text-accent-text"
                  : "bg-badge text-fg-muted"
              }`}
            >
              {pendingFiles.length}
            </span>
          </button>

          <button
            type="button"
            onClick={() => onChangeTab("history")}
            className={`inline-flex items-center gap-1.5 rounded-md px-2.5 py-1 text-xs font-medium transition ${
              activeTab === "history"
                ? "bg-accent-soft text-accent-text ring-1 ring-inset ring-accent-ring"
                : "text-fg-muted hover:bg-surface-hover hover:text-fg"
            }`}
          >
            <History className="h-3.5 w-3.5" />
            <span>Histórico</span>
          </button>
        </div>

        <div className="flex items-center gap-1">
          {branchName && (
            <span
              title={branchName}
              className="hidden max-w-[140px] items-center gap-1 truncate pr-1 font-mono text-[11px] text-fg-muted lg:inline-flex"
            >
              <GitBranch className="h-3 w-3 shrink-0" />
              <span className="truncate">{branchName}</span>
            </span>
          )}
          <button
            type="button"
            onClick={handleRefresh}
            title="Atualizar alterações e histórico"
            className="flex h-6 w-6 items-center justify-center rounded-md text-fg-muted transition hover:bg-surface-hover hover:text-fg"
          >
            <RefreshCw
              className={`h-3.5 w-3.5 ${isRefreshing ? "animate-spin" : ""}`}
            />
          </button>
          <button
            type="button"
            onClick={onToggleExpand}
            title={
              expanded
                ? "Restaurar divisão com terminal"
                : "Expandir em tela cheia"
            }
            className="flex h-6 w-6 items-center justify-center rounded-md text-fg-muted transition hover:bg-surface-hover hover:text-fg"
          >
            {expanded ? (
              <Minimize2 className="h-3.5 w-3.5" />
            ) : (
              <Maximize2 className="h-3.5 w-3.5" />
            )}
          </button>
          <button
            type="button"
            onClick={onClose}
            title="Fechar painel Git"
            className="flex h-6 w-6 items-center justify-center rounded-md text-fg-muted transition hover:bg-surface-hover hover:text-fg"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        </div>
      </div>

      {/* Body: active tab's left column(s) + single shared DiffViewer */}
      <div className="flex min-h-0 flex-1 overflow-hidden">
        {activeTab === "changes" ? (
          <div
            className={`flex shrink-0 flex-col border-r border-line-subtle bg-sidebar ${
              expanded ? "w-72" : "w-56"
            }`}
          >
            <div className="flex h-9 shrink-0 items-center justify-between border-b border-line-subtle px-3 text-[11px] font-medium text-fg-muted">
              <span>
                {pendingLoading
                  ? "Carregando..."
                  : pluralizeFiles(pendingFiles.length)}
              </span>
            </div>

            {pendingError ? (
              <div className="p-3 text-xs text-danger-text">{pendingError}</div>
            ) : !pendingLoading && pendingFiles.length === 0 ? (
              <div className="flex flex-1 flex-col items-center justify-center gap-2 p-4 text-center text-xs text-fg-muted">
                <CheckCircle2 className="h-6 w-6 text-emerald-500/70" />
                <span className="font-medium text-fg-secondary">
                  Working tree limpa
                </span>
                <span className="text-[11px]">
                  Nenhuma alteração pendente nesta branch.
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
            <div
              className={`flex min-h-0 flex-1 flex-col border-b border-line-subtle @[660px]:flex-none @[660px]:border-r @[660px]:border-b-0 ${
                expanded ? "@[660px]:w-64" : "@[660px]:w-52"
              }`}
            >
              <div className="flex h-9 shrink-0 items-center justify-between border-b border-line-subtle px-3 text-[11px] font-medium text-fg-muted">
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
                  <span>Carregando...</span>
                </div>
              ) : commitsError ? (
                <div className="p-3 text-xs text-danger-text">
                  {commitsError}
                </div>
              ) : commits.length === 0 ? (
                <div className="flex flex-1 items-center justify-center p-4 text-center text-xs text-fg-muted">
                  Nenhum commit encontrado nesta branch.
                </div>
              ) : (
                <div className="min-h-0 flex-1 overflow-y-auto">
                  {commits.map((commit) => (
                    <CommitRow
                      key={commit.hash}
                      commit={commit}
                      isSelected={commit.hash === selectedCommitHash}
                      onSelect={setSelectedCommitHash}
                    />
                  ))}

                  {commitsHasMore && (
                    <div className="p-2">
                      <button
                        type="button"
                        disabled={commitsLoadingMore}
                        onClick={handleLoadMoreCommits}
                        className="flex w-full items-center justify-center gap-1.5 rounded-md border border-line bg-surface px-2 py-1.5 text-[11px] font-medium text-fg-secondary transition hover:bg-surface-hover hover:text-fg disabled:opacity-50"
                      >
                        {commitsLoadingMore && (
                          <Loader2 className="h-3 w-3 animate-spin" />
                        )}
                        <span>Carregar mais commits</span>
                      </button>
                    </div>
                  )}
                </div>
              )}
            </div>

            {/* Column 2: Selected commit header + changed files */}
            <div
              className={`flex min-h-0 flex-1 flex-col @[660px]:flex-none @[660px]:border-r @[660px]:border-line-subtle ${
                expanded ? "@[660px]:w-64" : "@[660px]:w-52"
              }`}
            >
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
                        title={`Copiar hash completo (${selectedCommit.hash})`}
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
                        ? "Carregando arquivos..."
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
                      onSelect={handleSelectCommitFile}
                    />
                  )}
                </>
              ) : (
                <div className="flex flex-1 items-center justify-center p-4 text-center text-xs text-fg-muted">
                  Selecione um commit.
                </div>
              )}
            </div>
          </div>
        )}

        {/* Shared Diff column */}
        <div className="min-w-0 flex-1">
          <GitDiffView
            file={activeFile}
            diffResult={diffResult}
            loading={diffLoading}
            error={diffError}
          />
        </div>
      </div>
    </>
  );
});

interface GitPanelProps {
  workspacePath: string;
  branchName: string | null;
  expanded: boolean;
  onToggleExpand: () => void;
  onRefreshRepo: () => void;
  onClose: () => void;
}

export const GitPanel = memo(function GitPanel({
  workspacePath,
  branchName,
  expanded,
  onToggleExpand,
  onRefreshRepo,
  onClose,
}: GitPanelProps) {
  const [activeTab, setActiveTab] = useState<GitPanelTab>("changes");
  const [panelWidth, setPanelWidth] = useState<number>(() =>
    Math.max(
      MIN_PANEL_WIDTH,
      Math.min(820, Math.round(window.innerWidth * 0.54)),
    ),
  );
  const panelRef = useRef<HTMLElement | null>(null);

  const clampPanelWidth = useCallback((rawWidth: number) => {
    const parentWidth =
      panelRef.current?.parentElement?.clientWidth ?? window.innerWidth;
    const maxWidth = Math.max(MIN_PANEL_WIDTH, Math.round(parentWidth * 0.82));
    return Math.max(MIN_PANEL_WIDTH, Math.min(maxWidth, rawWidth));
  }, []);

  const resizeHandlers = useHorizontalResize({
    targetRef: panelRef,
    edge: "left",
    clampWidth: clampPanelWidth,
    onCommit: setPanelWidth,
  });

  const handleKeyDown = useCallback(
    (e: ReactKeyboardEvent<HTMLElement>) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        onClose();
      }
    },
    [onClose],
  );

  return (
    <aside
      ref={panelRef}
      tabIndex={-1}
      onKeyDown={handleKeyDown}
      style={
        expanded ? undefined : { width: `${panelWidth}px`, maxWidth: "82%" }
      }
      className={
        expanded
          ? "@container relative flex h-full min-w-0 flex-1 flex-col bg-surface outline-none"
          : "@container relative flex h-full shrink-0 flex-col border-l border-line-subtle bg-surface outline-none"
      }
    >
      {/* Left resize handle (only when docked side-by-side) */}
      {!expanded && (
        <div
          {...resizeHandlers}
          title="Arraste para redimensionar"
          className="absolute top-0 bottom-0 -left-1 z-20 w-2 cursor-col-resize transition-colors hover:bg-accent/40 active:bg-accent/60"
        />
      )}

      <GitPanelContent
        key={workspacePath}
        workspacePath={workspacePath}
        branchName={branchName}
        activeTab={activeTab}
        onChangeTab={setActiveTab}
        expanded={expanded}
        onToggleExpand={onToggleExpand}
        onRefreshRepo={onRefreshRepo}
        onClose={onClose}
      />
    </aside>
  );
});
