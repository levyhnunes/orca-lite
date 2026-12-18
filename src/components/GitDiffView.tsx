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
  FoldVertical,
  Loader2,
  UnfoldVertical,
} from "lucide-react";
import { parseUnifiedDiff, type DiffLine } from "../lib/gitDiff";
import { splitFilePath } from "../lib/paths";
import type { GitDiffResult, GitFileChange, GitFileStatus } from "../types";

const ROW_HEIGHT = 20;
const OVERSCAN_ROWS = 25;
const ESTIMATED_CHAR_WIDTH = 6.9;
const CODE_CHROME_WIDTH = 100; // 36px old + 36px new + 20px sign + 8px right padding
const META_CHROME_WIDTH = 96; // 72px gutter + 24px horizontal padding
const FIRST_CHANGE_HEADROOM_ROWS = 5;
const FALLBACK_HEADROOM_ROWS = 3;

function computeVisualLengths(lines: DiffLine[]): Int32Array {
  const lengths = new Int32Array(lines.length);
  for (let i = 0; i < lines.length; i++) {
    const content = lines[i].content;
    let visualLen = 0;
    for (let j = 0; j < content.length; j++) {
      visualLen += content.charCodeAt(j) === 9 ? 8 : 1;
    }
    lengths[i] = visualLen;
  }
  return lengths;
}

function buildInitialLayout(
  lines: DiffLine[],
  visualLengths: Int32Array,
  viewportWidth: number,
): { heights: Int32Array; offsets: Int32Array } {
  const count = lines.length;
  const heights = new Int32Array(count);
  const offsets = new Int32Array(count + 1);
  const codeCharsPerLine = Math.max(
    1,
    Math.floor(
      Math.max(120, viewportWidth - CODE_CHROME_WIDTH) / ESTIMATED_CHAR_WIDTH,
    ),
  );
  const metaCharsPerLine = Math.max(
    1,
    Math.floor(
      Math.max(120, viewportWidth - META_CHROME_WIDTH) / ESTIMATED_CHAR_WIDTH,
    ),
  );

  let y = 0;
  for (let i = 0; i < count; i++) {
    offsets[i] = y;
    const visualLen = visualLengths[i];
    let h = ROW_HEIGHT;
    if (visualLen > 0) {
      const kind = lines[i].kind;
      const charsPerLine =
        kind === "hunk" || kind === "meta"
          ? metaCharsPerLine
          : codeCharsPerLine;
      h = Math.max(1, Math.ceil(visualLen / charsPerLine)) * ROW_HEIGHT;
    }
    heights[i] = h;
    y += h;
  }
  offsets[count] = y;
  return { heights, offsets };
}

interface ScrollAnchor {
  filePath: string;
  targetFullFile: boolean;
  newLine: number | null;
  oldLine: number | null;
  offsetFromTopPx: number;
  preferFirstChange: boolean;
}

function resolveAnchorRowIndex(
  lines: DiffLine[],
  anchor: ScrollAnchor,
): { index: number; offsetFromTopPx: number } | null {
  if (lines.length === 0) return null;

  if (anchor.preferFirstChange) {
    for (let i = 0; i < lines.length; i++) {
      const kind = lines[i].kind;
      if (kind === "add" || kind === "del") {
        return { index: i, offsetFromTopPx: anchor.offsetFromTopPx };
      }
    }
  }

  if (anchor.newLine !== null) {
    for (let i = 0; i < lines.length; i++) {
      if (lines[i].newLine === anchor.newLine) {
        return { index: i, offsetFromTopPx: anchor.offsetFromTopPx };
      }
    }
  }

  if (anchor.oldLine !== null) {
    for (let i = 0; i < lines.length; i++) {
      if (lines[i].oldLine === anchor.oldLine) {
        return { index: i, offsetFromTopPx: anchor.offsetFromTopPx };
      }
    }
  }

  // Fallback when returning from an unchanged region in full-file mode to compact hunks:
  // jump to the closest available code line by line number.
  const targetLineNum = anchor.newLine ?? anchor.oldLine;
  if (targetLineNum !== null) {
    let bestIdx = -1;
    let bestDist = Number.POSITIVE_INFINITY;
    for (let i = 0; i < lines.length; i++) {
      const line = lines[i];
      if (line.kind === "hunk" || line.kind === "meta") continue;
      const candidate =
        anchor.newLine !== null
          ? (line.newLine ?? line.oldLine)
          : (line.oldLine ?? line.newLine);
      if (candidate === null) continue;
      const dist = Math.abs(candidate - targetLineNum);
      if (dist < bestDist) {
        bestDist = dist;
        bestIdx = i;
      }
    }
    if (bestIdx !== -1) {
      return {
        index: bestIdx,
        offsetFromTopPx: FALLBACK_HEADROOM_ROWS * ROW_HEIGHT,
      };
    }
  }

  return null;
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
  fullFile: boolean;
  renderedFullFile: boolean;
  loading: boolean;
  reloadingMode: boolean;
  error: string | null;
  onToggleFullFile: (nextFullFile: boolean) => void;
}

const EMPTY_INT32 = new Int32Array(0);
const EMPTY_OFFSETS = new Int32Array(1);

export const GitDiffView = memo(function GitDiffView({
  file,
  diffResult,
  fullFile,
  renderedFullFile,
  loading,
  reloadingMode,
  error,
  onToggleFullFile,
}: GitDiffViewProps) {
  const parsedLines = useMemo(
    () =>
      diffResult && !diffResult.isBinary
        ? parseUnifiedDiff(diffResult.diff, {
            omitSingleFullHunkHeader: renderedFullFile,
          })
        : [],
    [diffResult, renderedFullFile],
  );

  const visualLengths = useMemo(
    () => computeVisualLengths(parsedLines),
    [parsedLines],
  );

  const scrollRef = useRef<HTMLDivElement | null>(null);
  const rowsRef = useRef<HTMLDivElement | null>(null);
  const scrollRafRef = useRef<number | null>(null);
  const pendingAnchorRef = useRef<ScrollAnchor | null>(null);
  const layoutRef = useRef<{
    lines: DiffLine[];
    viewportWidth: number;
    heights: Int32Array;
    offsets: Int32Array;
  }>({
    lines: [],
    viewportWidth: 0,
    heights: EMPTY_INT32,
    offsets: EMPTY_OFFSETS,
  });
  const [scrollTop, setScrollTop] = useState(0);
  const [viewportHeight, setViewportHeight] = useState(600);
  const [viewportWidth, setViewportWidth] = useState(640);
  const [, setMeasureVersion] = useState(0);

  // Rebuild initial row heights & prefix offsets only when lines or wrap width change
  if (
    layoutRef.current.lines !== parsedLines ||
    layoutRef.current.viewportWidth !== viewportWidth
  ) {
    const { heights, offsets } = buildInitialLayout(
      parsedLines,
      visualLengths,
      viewportWidth,
    );
    layoutRef.current = {
      lines: parsedLines,
      viewportWidth,
      heights,
      offsets,
    };
  }

  const { heights, offsets } = layoutRef.current;
  const totalHeight = offsets[parsedLines.length] ?? 0;

  // Apply scroll anchor on same-file mode switch, or reset to top on file switch / fresh diff
  useLayoutEffect(() => {
    const el = scrollRef.current;
    const anchor = pendingAnchorRef.current;

    if (
      anchor &&
      file &&
      anchor.filePath === file.path &&
      anchor.targetFullFile === renderedFullFile
    ) {
      pendingAnchorRef.current = null;
      const resolved = resolveAnchorRowIndex(parsedLines, anchor);
      if (resolved) {
        const curOffsets = layoutRef.current.offsets;
        const curTotal = curOffsets[parsedLines.length] ?? 0;
        const viewH = el?.clientHeight || viewportHeight;
        const maxScrollTop = Math.max(0, curTotal - viewH);
        const targetY = Math.max(
          0,
          Math.min(
            maxScrollTop,
            (curOffsets[resolved.index] ?? 0) - resolved.offsetFromTopPx,
          ),
        );
        if (el) {
          el.scrollTop = targetY;
          el.scrollLeft = 0;
        }
        setScrollTop(targetY);
        return;
      }
    } else if (
      anchor &&
      (!file || anchor.filePath !== file.path)
    ) {
      pendingAnchorRef.current = null;
    }

    setScrollTop(0);
    if (el) {
      el.scrollTop = 0;
      el.scrollLeft = 0;
    }
  }, [file?.path, diffResult, renderedFullFile, parsedLines]);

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

  const handleToggleFullFile = useCallback(
    (nextFullFile: boolean) => {
      if (!file || reloadingMode) return;
      const curScrollTop = scrollRef.current?.scrollTop ?? scrollTop;
      const curOffsets = layoutRef.current.offsets;

      if (nextFullFile && curScrollTop < ROW_HEIGHT * 2) {
        pendingAnchorRef.current = {
          filePath: file.path,
          targetFullFile: true,
          newLine: null,
          oldLine: null,
          offsetFromTopPx: FIRST_CHANGE_HEADROOM_ROWS * ROW_HEIGHT,
          preferFirstChange: true,
        };
      } else if (parsedLines.length > 0) {
        const topIdx = findRowAtOffset(curOffsets, curScrollTop);
        let anchorIdx = -1;
        for (
          let i = topIdx;
          i < Math.min(parsedLines.length, topIdx + 30);
          i++
        ) {
          const kind = parsedLines[i].kind;
          if (kind !== "hunk" && kind !== "meta") {
            anchorIdx = i;
            break;
          }
        }
        if (anchorIdx !== -1) {
          const line = parsedLines[anchorIdx];
          pendingAnchorRef.current = {
            filePath: file.path,
            targetFullFile: nextFullFile,
            newLine: line.newLine,
            oldLine: line.oldLine,
            offsetFromTopPx: Math.max(0, curOffsets[anchorIdx] - curScrollTop),
            preferFirstChange: false,
          };
        } else {
          pendingAnchorRef.current = null;
        }
      } else {
        pendingAnchorRef.current = null;
      }

      onToggleFullFile(nextFullFile);
    },
    [file, onToggleFullFile, parsedLines, reloadingMode, scrollTop],
  );

  const firstVisible = findRowAtOffset(offsets, scrollTop);
  const lastVisible = findRowAtOffset(offsets, scrollTop + viewportHeight);
  const startIdx = Math.max(0, firstVisible - OVERSCAN_ROWS);
  const endIdx = Math.min(parsedLines.length, lastVisible + 1 + OVERSCAN_ROWS);
  const visibleLines = parsedLines.slice(startIdx, endIdx);

  // Reconcile estimated wrapped row heights with actual rendered DOM heights incrementally
  useLayoutEffect(() => {
    if (!isScrollable) return;
    const container = rowsRef.current;
    if (!container || visibleLines.length === 0) return;

    const children = container.children;
    const currentScrollTop = scrollRef.current?.scrollTop ?? scrollTop;
    let minChangedIdx = parsedLines.length;
    let scrollDelta = 0;

    for (let i = 0; i < children.length; i++) {
      const idx = startIdx + i;
      if (idx >= parsedLines.length) break;
      const actual = (children[i] as HTMLElement).offsetHeight;
      if (actual <= 0) continue;

      const prev = heights[idx];
      if (actual !== prev) {
        if (offsets[idx] < currentScrollTop) {
          scrollDelta += actual - prev;
        }
        heights[idx] = actual;
        if (idx < minChangedIdx) {
          minChangedIdx = idx;
        }
      }
    }

    if (minChangedIdx < parsedLines.length) {
      let y = offsets[minChangedIdx];
      for (let i = minChangedIdx; i < parsedLines.length; i++) {
        offsets[i] = y;
        y += heights[i];
      }
      offsets[parsedLines.length] = y;

      if (scrollDelta !== 0 && scrollRef.current) {
        scrollRef.current.scrollTop += scrollDelta;
        setScrollTop(scrollRef.current.scrollTop);
      }
      setMeasureVersion((v) => v + 1);
    }
  }, [isScrollable, startIdx, endIdx, parsedLines, viewportWidth, heights, offsets]);

  if (!file) {
    return (
      <div className="flex h-full flex-col items-center justify-center gap-2 p-6 text-center text-xs text-fg-muted">
        <FileCode2 className="h-6 w-6 opacity-50" />
        <span>Select a file to view its diff.</span>
      </div>
    );
  }

  const { dir, name } = splitFilePath(file.path);
  const isWholeFileStatus =
    file.status === "added" ||
    file.status === "untracked" ||
    file.status === "deleted";
  const showFullFileToggle =
    !error &&
    diffResult !== null &&
    !diffResult.isBinary &&
    (parsedLines.length > 0 || diffResult.truncated || fullFile || renderedFullFile) &&
    (fullFile || renderedFullFile || diffResult.truncated || !isWholeFileStatus);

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

        <div className="flex shrink-0 items-center gap-2">
          {showFullFileToggle && (
            <button
              type="button"
              disabled={reloadingMode}
              aria-pressed={fullFile}
              onClick={() => handleToggleFullFile(!fullFile)}
              title={
                fullFile
                  ? "Show changes only (compact hunks)"
                  : "Show full file diff"
              }
              className={`inline-flex h-[18px] items-center gap-1 rounded-[3px] border px-1.5 text-[10.5px] font-medium transition disabled:opacity-60 ${
                fullFile
                  ? "border-accent/40 bg-accent/15 text-accent"
                  : "border-line-subtle bg-surface text-fg-muted hover:border-line hover:bg-surface-hover hover:text-fg"
              }`}
            >
              {reloadingMode ? (
                <Loader2 className="h-3 w-3 animate-spin" />
              ) : fullFile ? (
                <FoldVertical className="h-3 w-3" />
              ) : (
                <UnfoldVertical className="h-3 w-3" />
              )}
              <span>Full file</span>
            </button>
          )}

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
      </div>

      {diffResult?.truncated && (
        <div className="flex shrink-0 items-center justify-between gap-2 border-b border-line-subtle bg-amber-500/10 px-3 py-1.5 text-[11px] text-amber-500">
          <div className="flex min-w-0 items-center gap-1.5">
            <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
            <span className="truncate">
              {renderedFullFile
                ? "Large file — showing only the first lines."
                : "Large diff — showing only the first hunks."}
            </span>
          </div>
          {renderedFullFile && (
            <button
              type="button"
              disabled={reloadingMode}
              onClick={() => handleToggleFullFile(false)}
              className="shrink-0 rounded-[3px] border border-amber-500/40 bg-amber-500/10 px-1.5 py-0.5 text-[10.5px] font-medium text-amber-500 transition hover:bg-amber-500/20 disabled:opacity-50"
            >
              Show changes only
            </button>
          )}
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
