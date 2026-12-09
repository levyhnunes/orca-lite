import { FolderPlus, GitFork, Terminal } from "lucide-react";

interface EmptyStateProps {
  onAddProject: () => void;
}

export function EmptyState({ onAddProject }: EmptyStateProps) {
  return (
    <div className="flex h-full w-full flex-col items-center justify-center bg-[#0d1015] px-6 text-center">
      <div className="mb-4 flex h-12 w-12 items-center justify-center rounded-xl border border-zinc-800 bg-[#121722] text-sky-400 shadow-lg">
        <Terminal className="h-6 w-6" />
      </div>
      <h1 className="text-lg font-semibold text-zinc-100">
        Bem-vindo ao Orca Lite
      </h1>
      <p className="mt-1.5 max-w-sm text-xs leading-relaxed text-zinc-400">
        Adicione uma pasta de projeto para abrir terminais em abas isoladas e
        gerenciar Git Worktrees com o backend nativo em Rust.
      </p>

      <button
        type="button"
        onClick={onAddProject}
        className="mt-6 inline-flex items-center gap-2 rounded-lg bg-sky-500 px-4 py-2 text-xs font-semibold text-slate-950 transition hover:bg-sky-400"
      >
        <FolderPlus className="h-4 w-4" />
        Adicionar Projeto (⌘O)
      </button>

      <div className="mt-8 grid max-w-md grid-cols-2 gap-3 text-left text-[11px] text-zinc-400">
        <div className="rounded-lg border border-zinc-800/80 bg-[#11151d] p-3">
          <div className="mb-1 flex items-center gap-1.5 font-medium text-zinc-200">
            <Terminal className="h-3.5 w-3.5 text-sky-400" />
            Abas persistentes
          </div>
          Troque entre projetos e worktrees sem matar seus agentes ou builds.
        </div>
        <div className="rounded-lg border border-zinc-800/80 bg-[#11151d] p-3">
          <div className="mb-1 flex items-center gap-1.5 font-medium text-zinc-200">
            <GitFork className="h-3.5 w-3.5 text-emerald-400" />
            Git Worktrees
          </div>
          Crie worktrees paralelas em segundos para rodar vários agentes.
        </div>
      </div>
    </div>
  );
}
