import {
  memo,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type PointerEvent as ReactPointerEvent,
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
const COMPACT_THRESHOLD = 660;
const DEFAULT_PANEL_WIDTH = 720;

interface GitPanelProps {
  workspacePath: string;
  branchName: string | null;
  expanded: boolean;
  onToggleExpand: () => void;
  onRefreshRepo: () => void;
  onClose: () => void;
}

function getDefaultWidth(): number {
  if (typeof window === "undefined") return DEFAULT_PANEL_WIDTH;
  return Math.max(
    MIN_PANEL_WIDTH,
    Math.min(820, Math.round(window.innerWidth * 0.54)),
  );
}

function pluralizeFiles(count: number): string {
  return count === 1 ? "1 arquivo alterado" : `${count} arquivos alterados`;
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
  const [panelWidth, setPanelWidth] = useState<number>(getDefaultWidth);

  // Pending changes state
  const [pendingFiles, setPendingFiles] = useState<GitFileChange[]>([]);
  const [pendingLoading, setPendingLoading] = useState(true);
  const [pendingError, setPendingError] = useState<string | null>(null);
  const [selectedPendingPath, setSelectedPendingPath] = useState<string | null>(
    null,
  );
  const [pendingDiff, setPendingDiff] = useState<GitDiffResult | null>(null);
  const [pendingDiffLoading, setPendingDiffLoading] = useState(false);
  const [pendingDiffError, setPendingDiffError] = useState<string | null>(null);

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
  const [commitDetail, setCommitDetail] = useState<GitCommitDetail | null>(null);
  const [commitDetailLoading, setCommitDetailLoading] = useState(false);
  const [commitDetailError, setCommitDetailError] = useState<string | null>(
    null,
  );

  const [selectedCommitFilePath, setSelectedCommitFilePath] = useState<
    string | null
  >(null);
  const [commitDiff, setCommitDiff] = useState<GitDiffResult | null>(null);
  const [commitDiffLoading, setCommitDiffLoading] = useState(false);
  const [commitDiffError, setCommitDiffError] = useState<string | null>(null);

  const [copiedHash, setCopiedHash] = useState<string | null>(null);
  const [refreshTick, setRefreshTick] = useState(0);

  // Immutable commit caches scoped to this panel instance (cleared on workspace change / refresh)
  const commitDetailCacheRef = useRef<Map<string, GitCommitDetail>>(new Map());
  const commitDiffCacheRef = useRef<Map<string, GitDiffResult>>(new Map());

  // Monotonic request guards to ignore stale responses
  const pendingReqRef = useRef(0);
  const pendingDiffReqRef = useRef(0);
  const historyReqRef = useRef(0);
  const commitDetailReqRef = useRef(0);
  const commitDiffReqRef = useRef(0);

  const panelRef = useRef<HTMLElement | null>(null);
  const dragCleanupRef = useRef<(() => void) | null>(null);

  // Reset caches & selections when workspace changes
  useEffect(() => {
    commitDetailCacheRef.current.clear();
    commitDiffCacheRef.current.clear();
    setPendingFiles([]);
    setSelectedPendingPath(null);
    setPendingDiff(null);
    setPendingError(null);
    setCommits([]);
    setCommitsHasMore(false);
    setCommitsLoaded(false);
    setCommitsError(null);
    setSelectedCommitHash(null);
    setCommitDetail(null);
    setSelectedCommitFilePath(null);
    setCommitDiff(null);
  }, [workspacePath]);

  // Clean up any active drag listeners on unmount
  useEffect(() => {
    return () => {
      dragCleanupRef.current?.();
    };
  }, []);

  // Load pending changes on workspace mount & manual refresh
  useEffect(() => {
    const reqId = ++pendingReqRef.current;
    setPendingLoading(true);
    setPendingError(null);

    gitPendingChanges(workspacePath)
      .then((files) => {
        if (pendingReqRef.current !== reqId) return;
        setPendingFiles(files);
        setSelectedPendingPath((prev) => {
          if (prev && files.some((f) => f.path === prev)) return prev;
          return files[0]?.path ?? null;
        });
      })
      .catch((err) => {
        if (pendingReqRef.current !== reqId) return;
        setPendingFiles([]);
        setSelectedPendingPath(null);
        setPendingError(String(err));
      })
      .finally(() => {
        if (pendingReqRef.current === reqId) {
          setPendingLoading(false);
        }
      });
  }, [workspacePath, refreshTick]);

  const selectedPendingFile = useMemo(
    () => pendingFiles.find((f) => f.path === selectedPendingPath) ?? null,
    [pendingFiles, selectedPendingPath],
  );

  // Load diff for the selected pending file
  useEffect(() => {
    if (activeTab !== "changes" || !selectedPendingFile) {
      if (!selectedPendingFile) {
        setPendingDiff(null);
        setPendingDiffError(null);
        setPendingDiffLoading(false);
      }
      return;
    }

    const reqId = ++pendingDiffReqRef.current;
    setPendingDiffLoading(true);
    setPendingDiffError(null);

    gitWorkingDiff({
      repoPath: workspacePath,
      filePath: selectedPendingFile.path,
      status: selectedPendingFile.status,
      oldPath: selectedPendingFile.oldPath,
    })
      .then((result) => {
        if (pendingDiffReqRef.current !== reqId) return;
        setPendingDiff(result);
      })
      .catch((err) => {
        if (pendingDiffReqRef.current !== reqId) return;
        setPendingDiff(null);
        setPendingDiffError(String(err));
      })
      .finally(() => {
        if (pendingDiffReqRef.current === reqId) {
          setPendingDiffLoading(false);
        }
      });
  }, [activeTab, workspacePath, selectedPendingFile, refreshTick]);

  // Lazy-load commit history when the user views the History tab (or refreshes while on it)
  useEffect(() => {
    if (activeTab !== "history" || commitsLoaded) return;

    const reqId = ++historyReqRef.current;
    setCommitsLoading(true);
    setCommitsError(null);

    gitCommitHistory({
      repoPath: workspacePath,
      limit: COMMITS_PAGE_SIZE,
      skip: 0,
    })
      .then((page) => {
        if (historyReqRef.current !== reqId) return;
        setCommits(page.commits);
        setCommitsHasMore(page.hasMore);
        setCommitsLoaded(true);
        setSelectedCommitHash((prev) => {
          if (prev && page.commits.some((c) => c.hash === prev)) return prev;
          return page.commits[0]?.hash ?? null;
        });
      })
      .catch((err) => {
        if (historyReqRef.current !== reqId) return;
        setCommits([]);
        setCommitsHasMore(false);
        setCommitsError(String(err));
      })
      .finally(() => {
        if (historyReqRef.current === reqId) {
          setCommitsLoading(false);
        }
      });
  }, [activeTab, commitsLoaded, workspacePath]);

  const selectedCommit = useMemo(
    () => commits.find((c) => c.hash === selectedCommitHash) ?? null,
    [commits, selectedCommitHash],
  );

  // Load changed files for selected commit (cached)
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
    const cached = commitDetailCacheRef.current.get(cacheKey);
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

    const reqId = ++commitDetailReqRef.current;
    setCommitDetailLoading(true);
    setCommitDetailError(null);

    gitCommitFiles(workspacePath, selectedCommitHash)
      .then((detail) => {
        if (commitDetailReqRef.current !== reqId) return;
        commitDetailCacheRef.current.set(cacheKey, detail);
        setCommitDetail(detail);
        setSelectedCommitFilePath(detail.files[0]?.path ?? null);
      })
      .catch((err) => {
        if (commitDetailReqRef.current !== reqId) return;
        setCommitDetail(null);
        setSelectedCommitFilePath(null);
        setCommitDetailError(String(err));
      })
      .finally(() => {
        if (commitDetailReqRef.current === reqId) {
          setCommitDetailLoading(false);
        }
      });
  }, [activeTab, workspacePath, selectedCommitHash]);

  const selectedCommitFile = useMemo(
    () =>
      commitDetail?.files.find((f) => f.path === selectedCommitFilePath) ??
      null,
    [commitDetail, selectedCommitFilePath],
  );

  // Load diff for selected file in selected commit (cached)
  useEffect(() => {
    if (
      activeTab !== "history" ||
      !selectedCommitHash ||
      !selectedCommitFile
    ) {
      if (!selectedCommitFile) {
        setCommitDiff(null);
        setCommitDiffError(null);
        setCommitDiffLoading(false);
      }
      return;
    }

    const cacheKey = `${workspacePath}:${selectedCommitHash}:${selectedCommitFile.path}`;
    const cached = commitDiffCacheRef.current.get(cacheKey);
    if (cached) {
      setCommitDiff(cached);
      setCommitDiffError(null);
      setCommitDiffLoading(false);
      return;
    }

    const reqId = ++commitDiffReqRef.current;
    setCommitDiffLoading(true);
    setCommitDiffError(null);

    gitCommitDiff({
      repoPath: workspacePath,
      commitHash: selectedCommitHash,
      filePath: selectedCommitFile.path,
      oldPath: selectedCommitFile.oldPath,
    })
      .then((result) => {
        if (commitDiffReqRef.current !== reqId) return;
        commitDiffCacheRef.current.set(cacheKey, result);
        setCommitDiff(result);
      })
      .catch((err) => {
        if (commitDiffReqRef.current !== reqId) return;
        setCommitDiff(null);
        setCommitDiffError(String(err));
      })
      .finally(() => {
        if (commitDiffReqRef.current === reqId) {
          setCommitDiffLoading(false);
        }
      });
  }, [activeTab, workspacePath, selectedCommitHash, selectedCommitFile]);

  const handleRefresh = useCallback(() => {
    commitDetailCacheRef.current.clear();
    commitDiffCacheRef.current.clear();
    setCommitsLoaded(false);
    setRefreshTick((t) => t + 1);
    onRefreshRepo();
  }, [onRefreshRepo]);

  const handleLoadMoreCommits = useCallback(() => {
    if (commitsLoadingMore || !commitsHasMore) return;
    const reqId = ++historyReqRef.current;
    setCommitsLoadingMore(true);

    gitCommitHistory({
      repoPath: workspacePath,
      limit: COMMITS_PAGE_SIZE,
      skip: commits.length,
    })
      .then((page) => {
        if (historyReqRef.current !== reqId) return;
        setCommits((prev) => [...prev, ...page.commits]);
        setCommitsHasMore(page.hasMore);
      })
      .catch((err) => {
        if (historyReqRef.current !== reqId) return;
        setCommitsError(String(err));
      })
      .finally(() => {
        if (historyReqRef.current === reqId) {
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

  const handleResizeStart = useCallback(
    (e: ReactPointerEvent<HTMLDivElement>) => {
      e.preventDefault();
      const parentWidth =
        panelRef.current?.parentElement?.clientWidth ?? window.innerWidth;
      const startX = e.clientX;
      const startWidth = panelRef.current?.getBoundingClientRect().width ?? panelWidth;
      const maxWidth = Math.max(MIN_PANEL_WIDTH, Math.round(parentWidth * 0.82));
      let rafId: number | null = null;
      let latestWidth = startWidth;

      const onPointerMove = (moveEv: PointerEvent) => {
        latestWidth = Math.round(
          Math.max(
            MIN_PANEL_WIDTH,
            Math.min(maxWidth, startWidth + (startX - moveEv.clientX)),
          ),
        );
        if (rafId === null) {
          rafId = window.requestAnimationFrame(() => {
            rafId = null;
            setPanelWidth(latestWidth);
          });
        }
      };

      const cleanup = () => {
        if (rafId !== null) {
          window.cancelAnimationFrame(rafId);
          rafId = null;
        }
        window.removeEventListener("pointermove", onPointerMove);
        window.removeEventListener("pointerup", cleanup);
        window.removeEventListener("pointercancel", cleanup);
        document.body.style.cursor = "";
        document.body.style.userSelect = "";
        dragCleanupRef.current = null;
      };

      document.body.style.cursor = "col-resize";
      document.body.style.userSelect = "none";
      window.addEventListener("pointermove", onPointerMove);
      window.addEventListener("pointerup", cleanup);
      window.addEventListener("pointercancel", cleanup);
      dragCleanupRef.current = cleanup;
    },
    [panelWidth],
  );

  const handleKeyDown = useCallback(
    (e: ReactKeyboardEvent<HTMLElement>) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        onClose();
      }
    },
    [onClose],
  );

  const isRefreshing =
    pendingLoading || (activeTab === "history" && commitsLoading);
  const isCompactHistory = !expanded && panelWidth < COMPACT_THRESHOLD;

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
          ? "relative flex h-full min-w-0 flex-1 flex-col bg-surface outline-none"
          : "relative flex h-full shrink-0 flex-col border-l border-line-subtle bg-surface outline-none"
      }
    >
      {/* Left resize handle (only when docked side-by-side) */}
      {!expanded && (
        <div
          onPointerDown={handleResizeStart}
          title="Arraste para redimensionar"
          className="absolute top-0 bottom-0 -left-1 z-20 w-2 cursor-col-resize transition-colors hover:bg-accent/40 active:bg-accent/60"
        />
      )}

      {/* Panel header: GitHub Desktop-style tabs + actions */}
      <div className="flex h-10 shrink-0 select-none items-center justify-between gap-2 border-b border-line-subtle bg-header px-2.5">
        <div className="flex items-center gap-1">
          <button
            type="button"
            onClick={() => setActiveTab("changes")}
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
            onClick={() => setActiveTab("history")}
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

      {/* Body */}
      {activeTab === "changes" ? (
        <div className="flex min-h-0 flex-1 overflow-hidden">
          {/* Pending files column */}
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
                showStageDot={true}
              />
            )}
          </div>

          {/* Pending diff column */}
          <div className="min-w-0 flex-1">
            <GitDiffView
              file={selectedPendingFile}
              diffResult={pendingDiff}
              loading={pendingDiffLoading}
              error={pendingDiffError}
            />
          </div>
        </div>
      ) : (
        <div className="flex min-h-0 flex-1 overflow-hidden">
          {/* Commits + Commit files (side-by-side when wide, stacked when compact) */}
          <div
            className={
              isCompactHistory
                ? "flex w-56 shrink-0 flex-col border-r border-line-subtle bg-sidebar"
                : "flex shrink-0 overflow-hidden bg-sidebar"
            }
          >
            {/* Column 1: Commits list */}
            <div
              className={
                isCompactHistory
                  ? "flex min-h-0 flex-1 flex-col border-b border-line-subtle"
                  : `flex shrink-0 flex-col border-r border-line-subtle ${
                      expanded ? "w-64" : "w-52"
                    }`
              }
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
                  {commits.map((commit) => {
                    const isSelected = commit.hash === selectedCommitHash;
                    return (
                      <button
                        key={commit.hash}
                        type="button"
                        onClick={() => setSelectedCommitHash(commit.hash)}
                        title={`${commit.subject}\n${commit.author} • ${formatAbsoluteTime(commit.timestamp)}`}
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
                          <span className="shrink-0">
                            {formatRelativeTime(commit.timestamp)}
                          </span>
                        </span>
                      </button>
                    );
                  })}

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
              className={
                isCompactHistory
                  ? "flex min-h-0 flex-1 flex-col"
                  : `flex shrink-0 flex-col border-r border-line-subtle ${
                      expanded ? "w-64" : "w-52"
                    }`
              }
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

          {/* Column 3: Commit file diff */}
          <div className="min-w-0 flex-1">
            <GitDiffView
              file={selectedCommitFile}
              diffResult={commitDiff}
              loading={commitDiffLoading}
              error={commitDiffError}
            />
          </div>
        </div>
      )}
    </aside>
  );
});
