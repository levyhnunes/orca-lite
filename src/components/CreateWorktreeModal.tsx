import { useEffect, useState } from "react";
import { GitFork, Loader2 } from "lucide-react";
import { gitListBranches } from "../lib/tauri";
import type { Project } from "../types";
import { Modal } from "./Modal";

interface CreateWorktreeModalProps {
  project: Project;
  worktreesDir: string | null;
  onClose: () => void;
  onCreate: (branchName: string, baseRef?: string) => Promise<void>;
}

function sanitizePreview(branch: string): string {
  return branch
    .trim()
    .replace(/[^a-zA-Z0-9._-]/g, "-")
    .replace(/^-+|-+$/g, "");
}

export function CreateWorktreeModal({
  project,
  worktreesDir,
  onClose,
  onCreate,
}: CreateWorktreeModalProps) {
  const [branchName, setBranchName] = useState("");
  const [baseRef, setBaseRef] = useState("");
  const [branches, setBranches] = useState<string[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    gitListBranches(project.path)
      .then((list) => setBranches(list))
      .catch(() => setBranches([]));
  }, [project.path]);

  const branchExists = branches.includes(branchName.trim());
  const folderSlug = sanitizePreview(branchName) || "<branch>";
  const previewPath = worktreesDir
    ? `${worktreesDir}/${folderSlug}`
    : `../${project.name}.worktrees/${folderSlug}`;

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!branchName.trim()) {
      setError("Informe o nome da branch.");
      return;
    }

    setLoading(true);
    setError(null);
    try {
      await onCreate(branchName.trim(), baseRef || undefined);
      onClose();
    } catch (err) {
      setError(String(err));
    } finally {
      setLoading(false);
    }
  };

  return (
    <Modal
      title={`Nova Git Worktree — ${project.emoji ? `${project.emoji} ` : ""}${project.name}`}
      icon={<GitFork className="h-4 w-4 text-emerald-400" />}
      error={error}
      onClose={onClose}
    >
      <form onSubmit={handleSubmit} className="space-y-4">
        <div>
          <label className="mb-1.5 block text-xs font-medium text-zinc-300">
            Nome da branch
          </label>
          <input
            autoFocus
            type="text"
            value={branchName}
            onChange={(e) => setBranchName(e.target.value)}
            placeholder="ex: feat/novo-terminal"
            className="w-full rounded-lg border border-zinc-700 bg-[#0b0e13] px-3 py-2 font-mono text-xs text-zinc-100 outline-none focus:border-sky-500"
          />
          {branchExists && (
            <p className="mt-1 text-[11px] text-sky-400">
              Branch local existente — será feito checkout direto nela.
            </p>
          )}
        </div>

        {!branchExists && branches.length > 0 && (
          <div>
            <label className="mb-1.5 block text-xs font-medium text-zinc-300">
              Branch base (opcional)
            </label>
            <select
              value={baseRef}
              onChange={(e) => setBaseRef(e.target.value)}
              className="w-full rounded-lg border border-zinc-700 bg-[#0b0e13] px-3 py-2 font-mono text-xs text-zinc-100 outline-none focus:border-sky-500"
            >
              <option value="">HEAD atual</option>
              {branches.map((b) => (
                <option key={b} value={b}>
                  {b}
                </option>
              ))}
            </select>
          </div>
        )}

        <div
          className="truncate rounded-lg border border-zinc-800/80 bg-[#0b0e13] px-3 py-2 text-[11px] text-zinc-400"
          title={previewPath}
        >
          <span className="text-zinc-500">Destino: </span>
          <span className="font-mono text-zinc-300">{previewPath}</span>
        </div>

        <div className="flex items-center justify-end gap-2 pt-1">
          <button
            type="button"
            onClick={onClose}
            disabled={loading}
            className="rounded-lg px-3 py-1.5 text-xs font-medium text-zinc-400 hover:bg-zinc-800 hover:text-zinc-200"
          >
            Cancelar
          </button>
          <button
            type="submit"
            disabled={loading}
            className="inline-flex items-center gap-1.5 rounded-lg bg-sky-500 px-3.5 py-1.5 text-xs font-semibold text-slate-950 transition hover:bg-sky-400 disabled:opacity-60"
          >
            {loading && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
            Criar worktree
          </button>
        </div>
      </form>
    </Modal>
  );
}
