import { memo, useMemo } from "react";
import {
  AlertTriangle,
  FileCode2,
  FileWarning,
  Loader2,
} from "lucide-react";
import { parseUnifiedDiff, splitFilePath } from "../lib/gitDiff";
import type { GitDiffResult, GitFileChange, GitFileStatus } from "../types";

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
  showStageDot?: boolean;
  emptyMessage?: string;
}

export const GitFileList = memo(function GitFileList({
  files,
  selectedPath,
  onSelect,
  showStageDot = false,
  emptyMessage = "Nenhum arquivo alterado.",
}: GitFileListProps) {
  if (files.length === 0) {
    return (
      <div className="flex flex-1 items-center justify-center p-4 text-center text-xs text-fg-muted">
        {emptyMessage}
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
              {dir && (
                <span className="text-fg-muted">{dir}</span>
              )}
              <span className="font-medium">{name}</span>
            </span>

            {showStageDot && file.staged && (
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
    () => (diffResult && !diffResult.isBinary ? parseUnifiedDiff(diffResult.diff) : []),
    [diffResult],
  );

  if (!file) {
    return (
      <div className="flex h-full flex-col items-center justify-center gap-2 p-6 text-center text-xs text-fg-muted">
        <FileCode2 className="h-6 w-6 opacity-50" />
        <span>Selecione um arquivo para visualizar o diff.</span>
      </div>
    );
  }

  const { dir, name } = splitFilePath(file.path);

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
        <div className="min-h-0 flex-1 overflow-auto font-mono text-[11.5px] leading-[1.55]">
          <table className="w-full border-collapse">
            <tbody>
              {parsedLines.map((line, idx) => {
                if (line.kind === "hunk") {
                  return (
                    <tr
                      key={idx}
                      className="bg-diff-hunk-bg text-diff-hunk-text"
                    >
                      <td
                        colSpan={2}
                        className="w-[72px] select-none border-r border-line-subtle/60 px-2 py-0.5 text-center text-[10px] opacity-70"
                      >
                        ···
                      </td>
                      <td className="px-3 py-0.5 whitespace-pre">
                        {line.content}
                      </td>
                    </tr>
                  );
                }

                if (line.kind === "meta") {
                  return (
                    <tr key={idx} className="text-fg-muted">
                      <td
                        colSpan={2}
                        className="select-none border-r border-line-subtle/60 px-2 py-0.5"
                      />
                      <td className="px-3 py-0.5 italic">{line.content}</td>
                    </tr>
                  );
                }

                const isAdd = line.kind === "add";
                const isDel = line.kind === "del";
                const rowBg = isAdd
                  ? "bg-diff-add-bg"
                  : isDel
                    ? "bg-diff-del-bg"
                    : "";
                const gutterBg = isAdd
                  ? "bg-diff-add-gutter text-diff-add-text"
                  : isDel
                    ? "bg-diff-del-gutter text-diff-del-text"
                    : "text-fg-muted/70";
                const sign = isAdd ? "+" : isDel ? "−" : " ";
                const signColor = isAdd
                  ? "text-diff-add-text"
                  : isDel
                    ? "text-diff-del-text"
                    : "text-transparent";

                return (
                  <tr key={idx} className={rowBg}>
                    <td
                      className={`w-[36px] select-none px-1.5 text-right text-[10.5px] tabular-nums ${gutterBg}`}
                    >
                      {line.oldLine ?? ""}
                    </td>
                    <td
                      className={`w-[36px] select-none border-r border-line-subtle/60 px-1.5 text-right text-[10.5px] tabular-nums ${gutterBg}`}
                    >
                      {line.newLine ?? ""}
                    </td>
                    <td className="whitespace-pre px-2 text-fg">
                      <span
                        className={`mr-1.5 inline-block w-2.5 select-none font-semibold ${signColor}`}
                      >
                        {sign}
                      </span>
                      {line.content}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
});
