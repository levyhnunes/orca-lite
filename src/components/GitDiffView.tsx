import {
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  AlertTriangle,
  FileCode2,
  FileWarning,
  Loader2,
} from "lucide-react";
import { parseUnifiedDiff, type DiffLine } from "../lib/gitDiff";
import { splitFilePath } from "../lib/paths";
import type { GitDiffResult, GitFileChange, GitFileStatus } from "../types";

const ROW_HEIGHT = 20;
const OVERSCAN_ROWS = 25;
const ESTIMATED_CHAR_WIDTH = 6.9;
const CODE_CHROME_WIDTH = 100; // 36px old + 36px new + 20px sign + 8px right padding
const META_CHROME_WIDTH = 96; // 72px gutter + 24px horizontal padding

function estimateWrappedHeight(line: DiffLine, viewportWidth: number): number {
  const chrome =
    line.kind === "hunk" || line.kind === "meta"
      ? META_CHROME_WIDTH
      : CODE_CHROME_WIDTH;
  const contentWidth = Math.max(120, viewportWidth - chrome);
  const charsPerLine = Math.max(
    1,
    Math.floor(contentWidth / ESTIMATED_CHAR_WIDTH),
  );
  const content = line.content;
  if (content.length === 0) return ROW_HEIGHT;

  let visualLen = 0;
  for (let i = 0; i < content.length; i++) {
    visualLen += content.charCodeAt(i) === 9 ? 8 : 1;
  }
  return Math.max(1, Math.ceil(visualLen / charsPerLine)) * ROW_HEIGHT;
}

function buildOffsets(
  lines: DiffLine[],
  viewportWidth: number,
  measured: Map<number, number>,
): Int32Array {
  const offsets = new Int32Array(lines.length + 1);
  let y = 0;
  for (let i = 0; i < lines.length; i++) {
    offsets[i] = y;
    y += measured.get(i) ?? estimateWrappedHeight(lines[i], viewportWidth);
  }
  offsets[lines.length] = y;
  return offsets;
}

function findRowAtOffset(offsets: Int32Array, targetY: number): number {
  const count = offsets.length - 1;
  if (count <= 0 || targetY <= 0) return 0;
  if (targetY >= offsets[count]) return count - 1;

  let lo = 0;
  let hi = count - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (offsets[mid] <= targetY) {
      lo = mid;
    } else {
      hi = mid - 1;
    }
  }
  return lo;
}

interface FileStatusBadgeProps {
  status: GitFileStatus;
  staged?: boolean;
  unstaged?: boolean;
}

const STATUS_STYLE: Record<
  GitFileStatus,
  { text: string; symbol: string; label: string }
> = {
  modified: {
    text: "text-amber-500",
    symbol: "M",
    label: "Modified",
  },
  added: {
    text: "text-emerald-500",
    symbol: "A",
    label: "Added",
  },
  untracked: {
    text: "text-emerald-500",
    symbol: "U",
    label: "Untracked",
  },
  deleted: {
    text: "text-red-500",
    symbol: "D",
    label: "Deleted",
  },
  renamed: {
    text: "text-sky-500",
    symbol: "R",
    label: "Renamed",
  },
  copied: {
    text: "text-sky-500",
    symbol: "C",
    label: "Copied",
  },
  conflicted: {
    text: "text-orange-500",
    symbol: "!",
    label: "Conflicted",
  },
};

const DIFF_LINE_STYLE = {
  add: {
    rowBg: "bg-diff-add-bg",
    gutterBg: "bg-diff-add-gutter text-diff-add-text",
    sign: "+",
    signColor: "text-diff-add-text",
  },
  del: {
    rowBg: "bg-diff-del-bg",
    gutterBg: "bg-diff-del-gutter text-diff-del-text",
    sign: "−",
    signColor: "text-diff-del-text",
  },
  context: {
    rowBg: "",
    gutterBg: "text-fg-muted/70",
    sign: " ",
    signColor: "text-transparent",
  },
} as const;

export const FileStatusBadge = memo(function FileStatusBadge({
  status,
  staged,
  unstaged,
}: FileStatusBadgeProps) {
  const meta = STATUS_STYLE[status] ?? STATUS_STYLE.modified;
  const stageHint =
    staged && unstaged
      ? " (staged and modified)"
      : staged
        ? " (staged)"
        : "";

  return (
    <span
      title={`${meta.label}${stageHint}`}
      className={`inline-flex w-3.5 shrink-0 items-center justify-center font-mono text-[11px] font-semibold leading-none ${meta.text}`}
    >
      {meta.symbol}
    </span>
  );
});

interface GitFileListProps {
  files: GitFileChange[];
  selectedPath: string | null;
  isFocused?: boolean;
  onSelect: (file: GitFileChange) => void;
}

export const GitFileList = memo(function GitFileList({
  files,
  selectedPath,
  isFocused = true,
  onSelect,
}: GitFileListProps) {
  const listRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!selectedPath) return;
    listRef.current
      ?.querySelector<HTMLElement>('[data-selected="true"]')
      ?.scrollIntoView({ block: "nearest" });
  }, [selectedPath]);

  if (files.length === 0) {
    return (
      <div className="flex flex-1 items-center justify-center p-4 text-center text-xs text-fg-muted">
        No changed files.
      </div>
    );
  }

  return (
    <div ref={listRef} className="min-h-0 flex-1 overflow-y-auto py-1">
      {files.map((file) => {
        const isSelected = file.path === selectedPath;
        const { dir, name } = splitFilePath(file.path);
        const title = file.oldPath
          ? `${file.oldPath} → ${file.path}`
          : file.path;

        return (
          <button
            key={file.path}
            type="button"
            data-selected={isSelected || undefined}
            onClick={() => onSelect(file)}
            title={title}
            className={`flex h-[24px] w-full items-center gap-2 px-2.5 text-left text-[12px] transition-colors ${
              isSelected
                ? isFocused
                  ? "bg-list-active text-list-active-fg"
                  : "bg-surface-hover text-fg"
                : "text-fg-secondary hover:bg-surface-hover hover:text-fg"
            }`}
          >
            <span className="min-w-0 flex-1 truncate">
              <span className="font-medium">{name}</span>
              {dir && (
                <span
                  className={`ml-1.5 text-[11px] ${
                    isSelected && isFocused
                      ? "text-list-active-fg/70"
                      : "text-fg-muted"
                  }`}
                >
                  {dir.replace(/\/$/, "")}
                </span>
              )}
            </span>

            {file.staged && (
              <span
                title={
                  file.unstaged ? "Partially staged" : "Staged for commit"
                }
                className="shrink-0 rounded-[2px] bg-emerald-500/15 px-1 py-px font-mono text-[9px] font-semibold uppercase text-emerald-500"
              >
                S
              </span>
            )}

            <FileStatusBadge
              status={file.status}
              staged={file.staged}
              unstaged={file.unstaged}
            />
          </button>
        );
      })}
    </div>
  );
});

interface GitDiffViewProps {
  file: GitFileChange | null;
  diffResult: GitDiffResult | null;
  loading: boolean;
  error: string | null;
}

export const GitDiffView = memo(function GitDiffView({
  file,
  diffResult,
  loading,
  error,
}: GitDiffViewProps) {
  const parsedLines = useMemo(
    () =>
      diffResult && !diffResult.isBinary
        ? parseUnifiedDiff(diffResult.diff)
        : [],
    [diffResult],
  );

  const scrollRef = useRef<HTMLDivElement | null>(null);
  const rowsRef = useRef<HTMLDivElement | null>(null);
  const scrollRafRef = useRef<number | null>(null);
  const measuredHeightsRef = useRef<Map<number, number>>(new Map());
  const prevLayoutRef = useRef<{ key: string; diff: GitDiffResult | null }>({
    key: "",
    diff: null,
  });
  const [scrollTop, setScrollTop] = useState(0);
  const [viewportHeight, setViewportHeight] = useState(600);
  const [viewportWidth, setViewportWidth] = useState(640);
  const [measureVersion, setMeasureVersion] = useState(0);

  // Reset scroll position when switching files or receiving a fresh diff
  useEffect(() => {
    setScrollTop(0);
    if (scrollRef.current) {
      scrollRef.current.scrollTop = 0;
      scrollRef.current.scrollLeft = 0;
    }
  }, [file?.path, diffResult]);

  const isScrollable = Boolean(
    file && !loading && !error && !diffResult?.isBinary && parsedLines.length > 0,
  );

  // Measure visible viewport dimensions for variable-height windowed rendering
  useEffect(() => {
    if (!isScrollable) return;
    const el = scrollRef.current;
    if (!el) return;

    if (el.clientHeight > 0) setViewportHeight(el.clientHeight);
    if (el.clientWidth > 0) setViewportWidth(el.clientWidth);
    const observer = new ResizeObserver((entries) => {
      const rect = entries[0]?.contentRect;
      if (!rect) return;
      const height = Math.round(rect.height);
      const width = Math.round(rect.width);
      if (height > 0) {
        setViewportHeight((prev) => (prev === height ? prev : height));
      }
      if (width > 0) {
        setViewportWidth((prev) => (prev === width ? prev : width));
      }
    });
    observer.observe(el);

    return () => {
      observer.disconnect();
      if (scrollRafRef.current !== null) {
        window.cancelAnimationFrame(scrollRafRef.current);
        scrollRafRef.current = null;
      }
    };
  }, [isScrollable]);

  const handleScroll = useCallback(() => {
    if (scrollRafRef.current !== null) return;
    scrollRafRef.current = window.requestAnimationFrame(() => {
      scrollRafRef.current = null;
      if (scrollRef.current) {
        setScrollTop(scrollRef.current.scrollTop);
      }
    });
  }, []);

  // Invalidate cached DOM row measurements whenever the diff or wrap width changes
  const layoutKey = `${file?.path ?? ""}\0${viewportWidth}`;
  if (
    prevLayoutRef.current.key !== layoutKey ||
    prevLayoutRef.current.diff !== diffResult
  ) {
    prevLayoutRef.current = { key: layoutKey, diff: diffResult };
    measuredHeightsRef.current.clear();
  }

  const offsets = useMemo(
    () => buildOffsets(parsedLines, viewportWidth, measuredHeightsRef.current),
    // measureVersion forces offset recomputation after DOM row heights are reconciled
    [parsedLines, viewportWidth, measureVersion],
  );
  const totalHeight = offsets[parsedLines.length] ?? 0;

  const firstVisible = findRowAtOffset(offsets, scrollTop);
  const lastVisible = findRowAtOffset(offsets, scrollTop + viewportHeight);
  const startIdx = Math.max(0, firstVisible - OVERSCAN_ROWS);
  const endIdx = Math.min(parsedLines.length, lastVisible + 1 + OVERSCAN_ROWS);
  const visibleLines = parsedLines.slice(startIdx, endIdx);

  // Reconcile estimated wrapped row heights with actual rendered DOM heights
  useLayoutEffect(() => {
    if (!isScrollable) return;
    const container = rowsRef.current;
    if (!container || visibleLines.length === 0) return;

    const measured = measuredHeightsRef.current;
    const children = container.children;
    const currentScrollTop = scrollRef.current?.scrollTop ?? scrollTop;
    let changed = false;
    let scrollDelta = 0;

    for (let i = 0; i < children.length; i++) {
      const idx = startIdx + i;
      if (idx >= parsedLines.length) break;
      const actual = (children[i] as HTMLElement).offsetHeight;
      if (actual <= 0) continue;

      const prev =
        measured.get(idx) ??
        estimateWrappedHeight(parsedLines[idx], viewportWidth);
      if (actual !== prev) {
        measured.set(idx, actual);
        changed = true;
        if (offsets[idx] < currentScrollTop) {
          scrollDelta += actual - prev;
        }
      }
    }

    if (changed) {
      if (scrollDelta !== 0 && scrollRef.current) {
        scrollRef.current.scrollTop += scrollDelta;
        setScrollTop(scrollRef.current.scrollTop);
      }
      setMeasureVersion((v) => v + 1);
    }
  }, [isScrollable, startIdx, endIdx, parsedLines, viewportWidth]);

  if (!file) {
    return (
      <div className="flex h-full flex-col items-center justify-center gap-2 p-6 text-center text-xs text-fg-muted">
        <FileCode2 className="h-6 w-6 opacity-50" />
        <span>Select a file to view its diff.</span>
      </div>
    );
  }

  const { dir, name } = splitFilePath(file.path);

  return (
    <div className="flex h-full min-w-0 flex-col bg-app">
      <div className="flex h-[26px] shrink-0 items-center justify-between gap-2 border-b border-line-subtle bg-header px-3 text-[11.5px]">
        <div
          className="min-w-0 flex-1 truncate font-mono text-[11.5px]"
          title={file.oldPath ? `${file.oldPath} → ${file.path}` : file.path}
        >
          {dir && <span className="text-fg-muted">{dir}</span>}
          <span className="font-semibold text-fg">{name}</span>
          {file.oldPath && (
            <span className="ml-2 text-[10.5px] text-fg-muted">
              ← {file.oldPath}
            </span>
          )}
        </div>

        {diffResult && !diffResult.isBinary && (
          <div className="flex shrink-0 items-center gap-1.5 font-mono text-[11px] font-medium">
            {diffResult.additions > 0 && (
              <span className="text-diff-add-text">
                +{diffResult.additions}
              </span>
            )}
            {diffResult.deletions > 0 && (
              <span className="text-diff-del-text">
                −{diffResult.deletions}
              </span>
            )}
          </div>
        )}
      </div>

      {diffResult?.truncated && (
        <div className="flex shrink-0 items-center gap-1.5 border-b border-line-subtle bg-amber-500/10 px-3 py-1.5 text-[11px] text-amber-500">
          <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
          <span>Large diff — showing only the first hunks.</span>
        </div>
      )}

      {loading ? (
        <div className="flex flex-1 items-center justify-center gap-2 text-xs text-fg-muted">
          <Loader2 className="h-4 w-4 animate-spin" />
          <span>Loading diff...</span>
        </div>
      ) : error ? (
        <div className="flex flex-1 flex-col items-center justify-center gap-2 p-6 text-center text-xs text-danger-text">
          <FileWarning className="h-5 w-5" />
          <span className="max-w-sm break-words">{error}</span>
        </div>
      ) : diffResult?.isBinary ? (
        <div className="flex flex-1 flex-col items-center justify-center gap-2 p-6 text-center text-xs text-fg-muted">
          <FileCode2 className="h-6 w-6 opacity-50" />
          <span>Binary file — diff preview unavailable.</span>
        </div>
      ) : parsedLines.length === 0 ? (
        <div className="flex flex-1 items-center justify-center p-6 text-center text-xs text-fg-muted">
          No content changes to display.
        </div>
      ) : (
        <div
          ref={scrollRef}
          onScroll={handleScroll}
          className="min-h-0 flex-1 overflow-y-auto overflow-x-hidden font-mono text-[11.5px]"
        >
          <div
            ref={rowsRef}
            className="w-full"
            style={{
              paddingTop: offsets[startIdx] ?? 0,
              paddingBottom: Math.max(0, totalHeight - (offsets[endIdx] ?? 0)),
            }}
          >
            {visibleLines.map((line, offset) => {
              const idx = startIdx + offset;

              if (line.kind === "hunk") {
                return (
                  <div
                    key={idx}
                    className="flex min-h-5 items-stretch bg-diff-hunk-bg leading-5 text-diff-hunk-text"
                  >
                    <span className="w-[72px] shrink-0 select-none border-r border-line-subtle/60 px-2 text-center text-[10px] opacity-70">
                      ···
                    </span>
                    <span className="min-w-0 flex-1 whitespace-pre-wrap [overflow-wrap:anywhere] px-3">
                      {line.content}
                    </span>
                  </div>
                );
              }

              if (line.kind === "meta") {
                return (
                  <div
                    key={idx}
                    className="flex min-h-5 items-stretch leading-5 text-fg-muted"
                  >
                    <span className="w-[72px] shrink-0 select-none border-r border-line-subtle/60 px-2" />
                    <span className="min-w-0 flex-1 whitespace-pre-wrap [overflow-wrap:anywhere] px-3 italic">
                      {line.content}
                    </span>
                  </div>
                );
              }

              const style = DIFF_LINE_STYLE[line.kind];

              return (
                <div
                  key={idx}
                  className={`flex min-h-5 items-stretch leading-5 ${style.rowBg}`}
                >
                  <span
                    className={`w-9 shrink-0 select-none px-1.5 text-right text-[10.5px] tabular-nums ${style.gutterBg}`}
                  >
                    {line.oldLine ?? ""}
                  </span>
                  <span
                    className={`w-9 shrink-0 select-none border-r border-line-subtle/60 px-1.5 text-right text-[10.5px] tabular-nums ${style.gutterBg}`}
                  >
                    {line.newLine ?? ""}
                  </span>
                  <span
                    className={`w-5 shrink-0 select-none pl-2 font-semibold ${style.signColor}`}
                  >
                    {style.sign}
                  </span>
                  <span className="min-w-0 flex-1 whitespace-pre-wrap [overflow-wrap:anywhere] pr-2 text-fg">
                    {line.content}
                  </span>
                </div>
              );
            })}
          </div>
        </div>
      )}
    </div>
  );
});
