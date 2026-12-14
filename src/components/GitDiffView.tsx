import {
  memo,
  useCallback,
  useEffect,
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
import { parseUnifiedDiff } from "../lib/gitDiff";
import { splitFilePath } from "../lib/paths";
import type { GitDiffResult, GitFileChange, GitFileStatus } from "../types";

const ROW_HEIGHT = 20;
const OVERSCAN_ROWS = 25;

interface FileStatusBadgeProps {
  status: GitFileStatus;
  staged?: boolean;
  unstaged?: boolean;
}

const STATUS_STYLE: Record<
  GitFileStatus,
  { border: string; text: string; symbol: string; label: string }
> = {
  modified: {
    border: "border-amber-500/60 bg-amber-500/10",
    text: "text-amber-500",
    symbol: "•",
    label: "Modificado",
  },
  added: {
    border: "border-emerald-500/60 bg-emerald-500/10",
    text: "text-emerald-500",
    symbol: "+",
    label: "Adicionado",
  },
  untracked: {
    border: "border-emerald-500/60 bg-emerald-500/10",
    text: "text-emerald-500",
    symbol: "+",
    label: "Novo arquivo (untracked)",
  },
  deleted: {
    border: "border-red-500/60 bg-red-500/10",
    text: "text-red-500",
    symbol: "−",
    label: "Removido",
  },
  renamed: {
    border: "border-sky-500/60 bg-sky-500/10",
    text: "text-sky-500",
    symbol: "→",
    label: "Renomeado",
  },
  copied: {
    border: "border-sky-500/60 bg-sky-500/10",
    text: "text-sky-500",
    symbol: "C",
    label: "Copiado",
  },
  conflicted: {
    border: "border-orange-500/70 bg-orange-500/15",
    text: "text-orange-500",
    symbol: "!",
    label: "Conflito",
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
      ? " (staged e modificado)"
      : staged
        ? " (staged)"
        : "";

  return (
    <span
      title={`${meta.label}${stageHint}`}
      className={`inline-flex h-4 w-4 shrink-0 items-center justify-center rounded-[3px] border font-mono text-[11px] font-bold leading-none ${meta.border} ${meta.text}`}
    >
      {meta.symbol}
    </span>
  );
});

interface GitFileListProps {
  files: GitFileChange[];
  selectedPath: string | null;
  onSelect: (file: GitFileChange) => void;
}

export const GitFileList = memo(function GitFileList({
  files,
  selectedPath,
  onSelect,
}: GitFileListProps) {
  if (files.length === 0) {
    return (
      <div className="flex flex-1 items-center justify-center p-4 text-center text-xs text-fg-muted">
        Nenhum arquivo alterado.
      </div>
    );
  }

  return (
    <div className="min-h-0 flex-1 overflow-y-auto py-1">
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
            onClick={() => onSelect(file)}
            title={title}
            className={`flex w-full items-center gap-2 px-2.5 py-1.5 text-left text-xs transition ${
              isSelected
                ? "bg-accent-soft text-fg"
                : "text-fg-secondary hover:bg-surface-hover hover:text-fg"
            }`}
          >
            <span className="min-w-0 flex-1 truncate">
              {dir && <span className="text-fg-muted">{dir}</span>}
              <span className="font-medium">{name}</span>
            </span>

            {file.staged && (
              <span
                title={
                  file.unstaged ? "Parcialmente staged" : "Staged para commit"
                }
                className="shrink-0 rounded bg-emerald-500/15 px-1 py-px font-mono text-[9px] font-semibold uppercase text-emerald-500"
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
  const scrollRafRef = useRef<number | null>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const [viewportHeight, setViewportHeight] = useState(600);

  // Reset scroll position when switching files or receiving a fresh diff
  useEffect(() => {
    setScrollTop(0);
    if (scrollRef.current) {
      scrollRef.current.scrollTop = 0;
      scrollRef.current.scrollLeft = 0;
    }
  }, [file?.path, diffResult]);

  // Measure visible viewport height for windowed rendering
  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;

    setViewportHeight(el.clientHeight || 600);
    const observer = new ResizeObserver((entries) => {
      const height = entries[0]?.contentRect.height;
      if (height) setViewportHeight(height);
    });
    observer.observe(el);

    return () => {
      observer.disconnect();
      if (scrollRafRef.current !== null) {
        window.cancelAnimationFrame(scrollRafRef.current);
        scrollRafRef.current = null;
      }
    };
  }, [parsedLines.length > 0]);

  const handleScroll = useCallback(() => {
    if (scrollRafRef.current !== null) return;
    scrollRafRef.current = window.requestAnimationFrame(() => {
      scrollRafRef.current = null;
      if (scrollRef.current) {
        setScrollTop(scrollRef.current.scrollTop);
      }
    });
  }, []);

  if (!file) {
    return (
      <div className="flex h-full flex-col items-center justify-center gap-2 p-6 text-center text-xs text-fg-muted">
        <FileCode2 className="h-6 w-6 opacity-50" />
        <span>Selecione um arquivo para visualizar o diff.</span>
      </div>
    );
  }

  const { dir, name } = splitFilePath(file.path);
  const startIdx = Math.max(
    0,
    Math.floor(scrollTop / ROW_HEIGHT) - OVERSCAN_ROWS,
  );
  const endIdx = Math.min(
    parsedLines.length,
    Math.ceil((scrollTop + viewportHeight) / ROW_HEIGHT) + OVERSCAN_ROWS,
  );
  const visibleLines = parsedLines.slice(startIdx, endIdx);

  return (
    <div className="flex h-full min-w-0 flex-col bg-app">
      <div className="flex h-9 shrink-0 items-center justify-between gap-2 border-b border-line-subtle bg-header px-3 text-xs">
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
          <span>Diff grande — exibindo apenas os primeiros trechos.</span>
        </div>
      )}

      {loading ? (
        <div className="flex flex-1 items-center justify-center gap-2 text-xs text-fg-muted">
          <Loader2 className="h-4 w-4 animate-spin" />
          <span>Carregando diff...</span>
        </div>
      ) : error ? (
        <div className="flex flex-1 flex-col items-center justify-center gap-2 p-6 text-center text-xs text-danger-text">
          <FileWarning className="h-5 w-5" />
          <span className="max-w-sm break-words">{error}</span>
        </div>
      ) : diffResult?.isBinary ? (
        <div className="flex flex-1 flex-col items-center justify-center gap-2 p-6 text-center text-xs text-fg-muted">
          <FileCode2 className="h-6 w-6 opacity-50" />
          <span>Arquivo binário — visualização de diff indisponível.</span>
        </div>
      ) : parsedLines.length === 0 ? (
        <div className="flex flex-1 items-center justify-center p-6 text-center text-xs text-fg-muted">
          Sem alterações de conteúdo para exibir.
        </div>
      ) : (
        <div
          ref={scrollRef}
          onScroll={handleScroll}
          className="min-h-0 flex-1 overflow-auto font-mono text-[11.5px]"
        >
          <div
            className="min-w-max"
            style={{
              paddingTop: startIdx * ROW_HEIGHT,
              paddingBottom: (parsedLines.length - endIdx) * ROW_HEIGHT,
            }}
          >
            {visibleLines.map((line, offset) => {
              const idx = startIdx + offset;

              if (line.kind === "hunk") {
                return (
                  <div
                    key={idx}
                    className="flex h-5 items-center bg-diff-hunk-bg leading-5 text-diff-hunk-text"
                  >
                    <span className="w-[72px] shrink-0 select-none border-r border-line-subtle/60 px-2 text-center text-[10px] opacity-70">
                      ···
                    </span>
                    <span className="flex-1 whitespace-pre px-3">
                      {line.content}
                    </span>
                  </div>
                );
              }

              if (line.kind === "meta") {
                return (
                  <div
                    key={idx}
                    className="flex h-5 items-center leading-5 text-fg-muted"
                  >
                    <span className="w-[72px] shrink-0 select-none border-r border-line-subtle/60 px-2" />
                    <span className="flex-1 whitespace-pre px-3 italic">
                      {line.content}
                    </span>
                  </div>
                );
              }

              const style = DIFF_LINE_STYLE[line.kind];

              return (
                <div
                  key={idx}
                  className={`flex h-5 items-center leading-5 ${style.rowBg}`}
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
                  <span className="flex-1 whitespace-pre px-2 text-fg">
                    <span
                      className={`mr-1.5 inline-block w-2.5 select-none font-semibold ${style.signColor}`}
                    >
                      {style.sign}
                    </span>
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
