import { memo } from "react";
import {
  ChevronDown,
  ChevronRight,
  FolderGit2,
  FolderOpen,
  FolderPlus,
  GitBranch,
  GitFork,
  RefreshCw,
  SmilePlus,
  Trash2,
} from "lucide-react";
import { useShallow } from "zustand/react/shallow";
import { useAppStore } from "../store/useAppStore";
import type { Project, RepoInfo, TerminalTab, WorktreeInfo } from "../types";

interface SidebarProps {
  onAddProject: () => void;
  onOpenEmojiPicker: (project: Project) => void;
  onOpenCreateWorktree: (project: Project) => void;
  onOpenRemoveWorktree: (project: Project, worktree: WorktreeInfo) => void;
}

interface ProjectItemProps {
  project: Project;
  repoInfo: RepoInfo | undefined;
  isExpanded: boolean;
  activeWorkspacePath: string | null;
  tabsByWorkspace: Record<string, TerminalTab[]>;
  onOpenEmojiPicker: (project: Project) => void;
  onOpenCreateWorktree: (project: Project) => void;
  onOpenRemoveWorktree: (project: Project, worktree: WorktreeInfo) => void;
}

function ProjectItem({
  project,
  repoInfo,
  isExpanded,
  activeWorkspacePath,
  tabsByWorkspace,
  onOpenEmojiPicker,
  onOpenCreateWorktree,
  onOpenRemoveWorktree,
}: ProjectItemProps) {
  const isGit = repoInfo?.isGitRepo ?? false;
  const extraWorktrees = (repoInfo?.worktrees ?? []).filter(
    (wt) => !wt.isMain && wt.path !== project.path,
  );
  const mainTabCount = tabsByWorkspace[project.path]?.length ?? 0;
  const isMainActive = activeWorkspacePath === project.path;

  const {
    selectWorkspace,
    toggleProjectCollapsed,
    refreshProjectGit,
    removeProject,
  } = useAppStore.getState();

  return (
    <div className="space-y-0.5">
      <div
        onClick={() => selectWorkspace(project.path)}
        className={`group flex cursor-pointer items-center gap-1.5 rounded-md px-1.5 py-1.5 text-xs transition ${
          isMainActive
            ? "bg-sky-500/15 text-zinc-100 ring-1 ring-inset ring-sky-500/30"
            : "text-zinc-300 hover:bg-zinc-800/60 hover:text-zinc-100"
        }`}
      >
        <button
          type="button"
          onClick={(e) => {
            e.stopPropagation();
            toggleProjectCollapsed(project.id);
          }}
          className={`flex h-4 w-4 shrink-0 items-center justify-center rounded text-zinc-500 hover:text-zinc-200 ${
            isGit ? "visible" : "invisible"
          }`}
        >
          {isExpanded ? (
            <ChevronDown className="h-3.5 w-3.5" />
          ) : (
            <ChevronRight className="h-3.5 w-3.5" />
          )}
        </button>

        <button
          type="button"
          onClick={(e) => {
            e.stopPropagation();
            onOpenEmojiPicker(project);
          }}
          title={
            project.emoji
              ? "Alterar emoji do projeto"
              : "Escolher emoji do projeto"
          }
          className="flex h-5 w-5 shrink-0 items-center justify-center rounded transition hover:bg-zinc-700/70"
        >
          {project.emoji ? (
            <span className="text-[14px] leading-none">{project.emoji}</span>
          ) : isGit ? (
            <FolderGit2 className="h-3.5 w-3.5 text-sky-400/90" />
          ) : (
            <FolderOpen className="h-3.5 w-3.5 text-zinc-400" />
          )}
        </button>

        <div className="min-w-0 flex-1">
          <div className="truncate font-medium leading-tight">
            {project.name}
          </div>
          {repoInfo?.currentBranch && (
            <div className="mt-0.5 flex items-center gap-1 text-[10px] text-zinc-500">
              <GitBranch className="h-2.5 w-2.5 shrink-0" />
              <span className="truncate font-mono">
                {repoInfo.currentBranch}
              </span>
            </div>
          )}
        </div>

        {mainTabCount > 0 && (
          <span className="rounded bg-zinc-800/90 px-1.5 py-0.5 font-mono text-[10px] text-zinc-400 group-hover:hidden">
            {mainTabCount}
          </span>
        )}

        <div className="hidden shrink-0 items-center gap-0.5 group-hover:flex">
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              onOpenEmojiPicker(project);
            }}
            title={project.emoji ? "Alterar emoji" : "Definir emoji"}
            className="rounded p-1 text-zinc-400 hover:bg-zinc-700/80 hover:text-amber-300"
          >
            <SmilePlus className="h-3 w-3" />
          </button>
          {isGit && (
            <>
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  onOpenCreateWorktree(project);
                }}
                title="Nova Git Worktree"
                className="rounded p-1 text-zinc-400 hover:bg-zinc-700/80 hover:text-sky-300"
              >
                <GitFork className="h-3 w-3" />
              </button>
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  refreshProjectGit(project.id);
                }}
                title="Atualizar worktrees"
                className="rounded p-1 text-zinc-400 hover:bg-zinc-700/80 hover:text-zinc-100"
              >
                <RefreshCw className="h-3 w-3" />
              </button>
            </>
          )}
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              removeProject(project.id);
            }}
            title="Remover projeto da lista"
            className="rounded p-1 text-zinc-400 hover:bg-red-500/20 hover:text-red-300"
          >
            <Trash2 className="h-3 w-3" />
          </button>
        </div>
      </div>

      {isGit && isExpanded && (
        <div className="ml-4 space-y-0.5 border-l border-zinc-800/80 pl-2">
          {extraWorktrees.map((wt) => {
            const isActive = activeWorkspacePath === wt.path;
            const wtTabCount = tabsByWorkspace[wt.path]?.length ?? 0;
            const label =
              wt.branch || (wt.isDetached ? `detached @ ${wt.head}` : wt.path);

            return (
              <div
                key={wt.path}
                onClick={() => selectWorkspace(wt.path)}
                title={wt.path}
                className={`group flex cursor-pointer items-center gap-1.5 rounded-md px-2 py-1 text-xs transition ${
                  isActive
                    ? "bg-sky-500/15 text-sky-200 ring-1 ring-inset ring-sky-500/30"
                    : "text-zinc-400 hover:bg-zinc-800/50 hover:text-zinc-200"
                }`}
              >
                <GitFork className="h-3 w-3 shrink-0 text-emerald-400/80" />
                <span className="min-w-0 flex-1 truncate font-mono text-[11px]">
                  {label}
                </span>
                {wtTabCount > 0 && (
                  <span className="rounded bg-zinc-800/90 px-1.5 py-0.5 font-mono text-[10px] text-zinc-400 group-hover:hidden">
                    {wtTabCount}
                  </span>
                )}
                <button
                  type="button"
                  onClick={(e) => {
                    e.stopPropagation();
                    onOpenRemoveWorktree(project, wt);
                  }}
                  title="Remover worktree"
                  className="hidden rounded p-0.5 text-zinc-500 hover:bg-red-500/20 hover:text-red-300 group-hover:block"
                >
                  <Trash2 className="h-3 w-3" />
                </button>
              </div>
            );
          })}

          <button
            type="button"
            onClick={() => onOpenCreateWorktree(project)}
            className="flex w-full items-center gap-1.5 rounded-md px-2 py-1 text-[11px] text-zinc-500 transition hover:bg-zinc-800/50 hover:text-sky-300"
          >
            <GitFork className="h-3 w-3" />
            <span>Nova worktree...</span>
          </button>
        </div>
      )}
    </div>
  );
}

export const Sidebar = memo(function Sidebar({
  onAddProject,
  onOpenEmojiPicker,
  onOpenCreateWorktree,
  onOpenRemoveWorktree,
}: SidebarProps) {
  const {
    projects,
    repoInfoByProjectId,
    collapsedProjects,
    activeWorkspacePath,
    tabsByWorkspace,
  } = useAppStore(
    useShallow((s) => ({
      projects: s.projects,
      repoInfoByProjectId: s.repoInfoByProjectId,
      collapsedProjects: s.collapsedProjects,
      activeWorkspacePath: s.activeWorkspacePath,
      tabsByWorkspace: s.tabsByWorkspace,
    })),
  );

  return (
    <aside className="flex h-full w-64 shrink-0 select-none flex-col border-r border-zinc-800/80 bg-[#0b0e13]">
      <div
        data-tauri-drag-region
        className="flex h-11 shrink-0 items-center justify-between border-b border-zinc-800/60 pl-[76px] pr-3"
      >
        <span
          data-tauri-drag-region
          className="text-xs font-semibold tracking-wide text-zinc-300"
        >
          Orca Lite
        </span>
        <button
          type="button"
          onClick={onAddProject}
          title="Adicionar projeto (⌘O)"
          className="flex h-6 w-6 items-center justify-center rounded-md text-zinc-400 transition hover:bg-zinc-800 hover:text-zinc-100"
        >
          <FolderPlus className="h-3.5 w-3.5" />
        </button>
      </div>

      <div className="flex-1 space-y-1 overflow-y-auto px-2 py-2.5">
        <div className="px-2 pb-1 text-[10px] font-semibold uppercase tracking-wider text-zinc-500">
          Projetos
        </div>

        {projects.length === 0 ? (
          <div className="px-2 py-6 text-center text-xs text-zinc-500">
            Nenhum projeto adicionado ainda.
          </div>
        ) : (
          projects.map((project) => (
            <ProjectItem
              key={project.id}
              project={project}
              repoInfo={repoInfoByProjectId[project.id]}
              isExpanded={!collapsedProjects[project.id]}
              activeWorkspacePath={activeWorkspacePath}
              tabsByWorkspace={tabsByWorkspace}
              onOpenEmojiPicker={onOpenEmojiPicker}
              onOpenCreateWorktree={onOpenCreateWorktree}
              onOpenRemoveWorktree={onOpenRemoveWorktree}
            />
          ))
        )}
      </div>

      <div className="border-t border-zinc-800/70 p-2.5">
        <button
          type="button"
          onClick={onAddProject}
          className="flex w-full items-center justify-center gap-2 rounded-md border border-zinc-700/80 bg-zinc-900/80 px-3 py-1.5 text-xs font-medium text-zinc-200 transition hover:border-sky-500/50 hover:bg-zinc-800"
        >
          <FolderPlus className="h-3.5 w-3.5 text-sky-400" />
          Adicionar Projeto
        </button>
        <div className="mt-2 flex items-center justify-between px-1 text-[10px] text-zinc-500">
          <span>⌘T nova aba</span>
          <span>⌘W fechar</span>
          <span>⌘K limpar</span>
        </div>
      </div>
    </aside>
  );
});
