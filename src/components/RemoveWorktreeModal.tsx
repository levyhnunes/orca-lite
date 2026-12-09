import { useEffect, useState } from "react";
import { AlertTriangle, Loader2, X } from "lucide-react";
import type { Project, WorktreeInfo } from "../types";

interface RemoveWorktreeModalProps {
  project: Project;
  worktree: WorktreeInfo;
  onClose: () => void;
  onConfirm: (force: boolean, deleteBranch: boolean) => Promise<void>;
}

export function RemoveWorktreeModal({
  project,
  worktree,
  onClose,
  onConfirm,
}: RemoveWorktreeModalProps) {
  const [force, setForce] = useState(false);
  const [deleteBranch, setDeleteBranch] = useState(false);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onClose]);

  const handleConfirm = async () => {
    setLoading(true);
    setError(null);
    try {
      await onConfirm(force, deleteBranch);
      onClose();
    } catch (err) {
      setError(String(err));
    } finally {
      setLoading(false);
    }
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4 backdrop-blur-xs"
      onClick={onClose}
    >
      <div
        className="w-full max-w-md rounded-xl border border-zinc-800 bg-[#12161f] p-5 shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="mb-3 flex items-center justify-between">
          <div className="flex items-center gap-2">
            <AlertTriangle className="h-4 w-4 text-amber-400" />
            <h2 className="text-sm font-semibold text-zinc-100">
              Remover Worktree — {project.name}
            </h2>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="rounded p-1 text-zinc-500 hover:bg-zinc-800 hover:text-zinc-200"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <p className="text-xs leading-relaxed text-zinc-400">
          Isso fechará os terminais abertos nesta worktree e removerá o diretório:
        </p>
        <div className="mt-2 truncate rounded-lg border border-zinc-800 bg-[#0b0e13] px-3 py-2 font-mono text-[11px] text-zinc-300">
          {worktree.path}
        </div>

        <div className="mt-4 space-y-2.5 text-xs text-zinc-300">
          <label className="flex cursor-pointer items-center gap-2">
            <input
              type="checkbox"
              checked={force}
              onChange={(e) => setForce(e.target.checked)}
              className="rounded border-zinc-700 bg-zinc-900 accent-sky-500"
            />
            <span>Forçar remoção (--force) caso existam alterações pendentes</span>
          </label>

          {worktree.branch && (
            <label className="flex cursor-pointer items-center gap-2">
              <input
                type="checkbox"
                checked={deleteBranch}
                onChange={(e) => setDeleteBranch(e.target.checked)}
                className="rounded border-zinc-700 bg-zinc-900 accent-sky-500"
              />
              <span>
                Também apagar branch local{" "}
                <code className="rounded bg-zinc-800 px-1 py-0.5 font-mono text-[11px] text-sky-300">
                  {worktree.branch}
                </code>
              </span>
            </label>
          )}
        </div>

        {error && (
          <div className="mt-3 rounded-lg border border-red-500/30 bg-red-500/10 px-3 py-2 text-xs text-red-300">
            {error}
          </div>
        )}

        <div className="mt-5 flex items-center justify-end gap-2">
          <button
            type="button"
            onClick={onClose}
            disabled={loading}
            className="rounded-lg px-3 py-1.5 text-xs font-medium text-zinc-400 hover:bg-zinc-800 hover:text-zinc-200"
          >
            Cancelar
          </button>
          <button
            type="button"
            onClick={handleConfirm}
            disabled={loading}
            className="inline-flex items-center gap-1.5 rounded-lg bg-red-500 px-3.5 py-1.5 text-xs font-semibold text-white transition hover:bg-red-400 disabled:opacity-60"
          >
            {loading && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
            Remover
          </button>
        </div>
      </div>
    </div>
  );
}
