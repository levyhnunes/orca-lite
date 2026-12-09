import { useState } from "react";
import { AlertTriangle, Loader2 } from "lucide-react";
import type { Project, WorktreeInfo } from "../types";
import { Modal } from "./Modal";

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
    <Modal
      title={`Remover Worktree — ${project.emoji ? `${project.emoji} ` : ""}${project.name}`}
      icon={<AlertTriangle className="h-4 w-4 text-amber-500" />}
      error={error}
      onClose={onClose}
    >
      <p className="text-xs leading-relaxed text-fg-muted">
        Isso fechará os terminais abertos nesta worktree e removerá o diretório:
      </p>
      <div className="mt-2 truncate rounded-lg border border-line-subtle bg-input px-3 py-2 font-mono text-[11px] text-fg-secondary">
        {worktree.path}
      </div>

      <div className="mt-4 space-y-2.5 text-xs text-fg-secondary">
        <label className="flex cursor-pointer items-center gap-2">
          <input
            type="checkbox"
            checked={force}
            onChange={(e) => setForce(e.target.checked)}
            className="rounded border-line bg-input accent-accent"
          />
          <span>Forçar remoção (--force) caso existam alterações pendentes</span>
        </label>

        {worktree.branch && (
          <label className="flex cursor-pointer items-center gap-2">
            <input
              type="checkbox"
              checked={deleteBranch}
              onChange={(e) => setDeleteBranch(e.target.checked)}
              className="rounded border-line bg-input accent-accent"
            />
            <span>
              Também apagar branch local{" "}
              <code className="rounded bg-badge px-1 py-0.5 font-mono text-[11px] text-accent-text">
                {worktree.branch}
              </code>
            </span>
          </label>
        )}
      </div>

      <div className="mt-5 flex items-center justify-end gap-2">
        <button
          type="button"
          onClick={onClose}
          disabled={loading}
          className="rounded-lg px-3 py-1.5 text-xs font-medium text-fg-muted hover:bg-surface-hover hover:text-fg"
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
    </Modal>
  );
}
