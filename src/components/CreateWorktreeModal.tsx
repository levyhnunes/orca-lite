import { useEffect, useState } from "react";
import { GitBranchPlus, Loader2 } from "lucide-react";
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
  const pathSep = worktreesDir?.includes("\\") ? "\\" : "/";
  const previewPath = worktreesDir
    ? `${worktreesDir}${pathSep}${folderSlug}`
    : `../${project.name}.worktrees/${folderSlug}`;

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!branchName.trim()) {
      setError("Enter a branch name.");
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
      title={`New Git Worktree — ${project.emoji ? `${project.emoji} ` : ""}${project.name}`}
      icon={<GitBranchPlus className="h-4 w-4 text-worktree-icon" />}
      error={error}
      onClose={onClose}
    >
      <form onSubmit={handleSubmit} className="space-y-4">
        <div>
          <label className="mb-1.5 block text-xs font-medium text-fg-secondary">
            Branch name
          </label>
          <input
            autoFocus
            type="text"
            value={branchName}
            onChange={(e) => setBranchName(e.target.value)}
            placeholder="e.g., feat/new-terminal"
            className="w-full rounded-[2px] border border-line bg-input px-2.5 py-1.5 font-mono text-xs text-fg outline-none focus:border-accent"
          />
          {branchExists && (
            <p className="mt-1 text-[11px] text-accent-text">
              Existing local branch — will be checked out directly.
            </p>
          )}
        </div>

        {!branchExists && branches.length > 0 && (
          <div>
            <label className="mb-1.5 block text-xs font-medium text-fg-secondary">
              Base branch (optional)
            </label>
            <select
              value={baseRef}
              onChange={(e) => setBaseRef(e.target.value)}
              className="w-full rounded-[2px] border border-line bg-input px-2.5 py-1.5 font-mono text-xs text-fg outline-none focus:border-accent"
            >
              <option value="">Current HEAD</option>
              {branches.map((b) => (
                <option key={b} value={b}>
                  {b}
                </option>
              ))}
            </select>
          </div>
        )}

        <div
          className="truncate rounded-[3px] border border-line-subtle bg-input/60 px-2.5 py-1.5 text-[11px] text-fg-muted"
          title={previewPath}
        >
          <span className="text-fg-muted">Destination: </span>
          <span className="font-mono text-fg-secondary">{previewPath}</span>
        </div>

        <div className="flex items-center justify-end gap-2 pt-1">
          <button
            type="button"
            onClick={onClose}
            disabled={loading}
            className="rounded-[2px] border border-line bg-surface px-3 py-1.5 text-xs font-medium text-fg transition hover:bg-surface-hover"
          >
            Cancel
          </button>
          <button
            type="submit"
            disabled={loading}
            className="inline-flex items-center gap-1.5 rounded-[2px] bg-accent px-3.5 py-1.5 text-xs font-medium text-accent-fg transition hover:bg-accent-hover disabled:opacity-60"
          >
            {loading && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
            Create worktree
          </button>
        </div>
      </form>
    </Modal>
  );
}
