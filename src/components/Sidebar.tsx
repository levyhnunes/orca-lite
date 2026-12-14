import {
  memo,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type PointerEvent as ReactPointerEvent,
} from "react";
import {
  Bot,
  ChevronDown,
  ChevronRight,
  FolderGit2,
  FolderOpen,
  FolderPlus,
  GitBranch,
  GitFork,
  Palette,
  PanelLeft,
  RefreshCw,
  SmilePlus,
  Trash2,
} from "lucide-react";
import { useShallow } from "zustand/react/shallow";
import { aggregateWorkspaceSummaries } from "../lib/agentSignals";
import {
  clampSidebarWidth,
  DEFAULT_SIDEBAR_WIDTH,
  useAppStore,
} from "../store/useAppStore";
import { AgentStatusBadge } from "./AgentStatusBadge";
import { ProjectFilterMenu } from "./ProjectFilterMenu";

export { PROJECT_FILTER_BUTTON_ID } from "./ProjectFilterMenu";
import type {
  Project,
  RepoInfo,
  TerminalTab,
  WorktreeInfo,
} from "../types";

interface SidebarProps {
  onAddProject: () => void;
  onOpenThemeModal: () => void;
  onOpenAgentHooksModal: () => void;
  onOpenEmojiPicker: (project: Project) => void;
  onOpenCreateWorktree: (project: Project) => void;
  onOpenRemoveWorktree: (project: Project, worktree: WorktreeInfo) => void;
}

interface WorkspaceStatusSlotProps {
  workspacePath: string;
  rolledUpPaths?: string[];
  tabCount: number;
  hideBadgeOnHover: boolean;
}

const WorkspaceStatusSlot = memo(function WorkspaceStatusSlot({
  workspacePath,
  rolledUpPaths,
  tabCount,
  hideBadgeOnHover,
}: WorkspaceStatusSlotProps) {
  const directSummary = useAppStore((s) =>
    rolledUpPaths ? undefined : s.agentSummaryByWorkspace[workspacePath],
  );
  const rolledUpSummary = useAppStore(
    useShallow((s) =>
      rolledUpPaths
        ? aggregateWorkspaceSummaries(rolledUpPaths, s.agentSummaryByWorkspace)
        : undefined,
    ),
  );
  const summary = rolledUpPaths ? rolledUpSummary : directSummary;

  if (summary) {
    return (
      <AgentStatusBadge
        variant="sidebar"
        hideOnHover={hideBadgeOnHover}
        status={summary.status}
        count={summary.count}
        reason={summary.reason}
        agentName={summary.agentName}
        message={summary.message}
      />
    );
  }

  if (tabCount > 0) {
    return (
      <span className="rounded bg-badge px-1.5 py-0.5 font-mono text-[10px] text-fg-muted group-hover:hidden">
        {tabCount}
      </span>
    );
  }

  return null;
});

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

const ProjectItem = memo(function ProjectItem({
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
  const extraWorktrees = useMemo(
    () =>
      (repoInfo?.worktrees ?? []).filter(
        (wt) => !wt.isMain && wt.path !== project.path,
      ),
    [project.path, repoInfo?.worktrees],
  );
  const mainTabCount = tabsByWorkspace[project.path]?.length ?? 0;
  // When a project is collapsed, roll up agent summaries from its hidden worktrees too.
  const collapsedWorkspacePaths = useMemo(
    () =>
      !isExpanded && extraWorktrees.length > 0
        ? [project.path, ...extraWorktrees.map((wt) => wt.path)]
        : undefined,
    [extraWorktrees, isExpanded, project.path],
  );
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
            ? "bg-accent-soft text-fg ring-1 ring-inset ring-accent-ring"
            : "text-fg-secondary hover:bg-surface-hover hover:text-fg"
        }`}
      >
        <button
          type="button"
          onClick={(e) => {
            e.stopPropagation();
            toggleProjectCollapsed(project.id);
          }}
          className={`flex h-4 w-4 shrink-0 items-center justify-center rounded text-fg-muted hover:text-fg ${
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
          className="flex h-5 w-5 shrink-0 items-center justify-center rounded transition hover:bg-surface-hover"
        >
          {project.emoji ? (
            <span className="text-[14px] leading-none">{project.emoji}</span>
          ) : isGit ? (
            <FolderGit2 className="h-3.5 w-3.5 text-accent-icon" />
          ) : (
            <FolderOpen className="h-3.5 w-3.5 text-fg-muted" />
          )}
        </button>

        <div className="min-w-0 flex-1">
          <div className="truncate font-medium leading-tight">
            {project.name}
          </div>
          {repoInfo?.currentBranch && (
            <div className="mt-0.5 flex items-center gap-1 text-[10px] text-fg-muted">
              <GitBranch className="h-2.5 w-2.5 shrink-0" />
              <span className="truncate font-mono">
                {repoInfo.currentBranch}
              </span>
            </div>
          )}
        </div>

        <WorkspaceStatusSlot
          workspacePath={project.path}
          rolledUpPaths={collapsedWorkspacePaths}
          tabCount={mainTabCount}
          hideBadgeOnHover={true}
        />

        <div className="hidden shrink-0 items-center gap-0.5 group-hover:flex">
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              onOpenEmojiPicker(project);
            }}
            title={project.emoji ? "Alterar emoji" : "Definir emoji"}
            className="rounded p-1 text-fg-muted hover:bg-surface-hover hover:text-amber-500"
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
                className="rounded p-1 text-fg-muted hover:bg-surface-hover hover:text-accent-text"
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
                className="rounded p-1 text-fg-muted hover:bg-surface-hover hover:text-fg"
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
            className="rounded p-1 text-fg-muted hover:bg-danger-soft hover:text-danger-text"
          >
            <Trash2 className="h-3 w-3" />
          </button>
        </div>
      </div>

      {isGit && isExpanded && (
        <div className="ml-4 space-y-0.5 border-l border-line-subtle pl-2">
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
                    ? "bg-accent-soft text-accent-text ring-1 ring-inset ring-accent-ring"
                    : "text-fg-muted hover:bg-surface-hover hover:text-fg"
                }`}
              >
                <GitFork className="h-3 w-3 shrink-0 text-worktree-icon" />
                <span className="min-w-0 flex-1 truncate font-mono text-[11px]">
                  {label}
                </span>
                <WorkspaceStatusSlot
                  workspacePath={wt.path}
                  tabCount={wtTabCount}
                  hideBadgeOnHover={false}
                />
                <button
                  type="button"
                  onClick={(e) => {
                    e.stopPropagation();
                    onOpenRemoveWorktree(project, wt);
                  }}
                  title="Remover worktree"
                  className="hidden rounded p-0.5 text-fg-muted hover:bg-danger-soft hover:text-danger-text group-hover:block"
                >
                  <Trash2 className="h-3 w-3" />
                </button>
              </div>
            );
          })}

          <button
            type="button"
            onClick={() => onOpenCreateWorktree(project)}
            className="flex w-full items-center gap-1.5 rounded-md px-2 py-1 text-[11px] text-fg-muted transition hover:bg-surface-hover hover:text-accent-text"
          >
            <GitFork className="h-3 w-3" />
            <span>Nova worktree...</span>
          </button>
        </div>
      )}
    </div>
  );
});

export const Sidebar = memo(function Sidebar({
  onAddProject,
  onOpenThemeModal,
  onOpenAgentHooksModal,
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
    projectFilterIds,
    sidebarWidth,
  } = useAppStore(
    useShallow((s) => ({
      projects: s.projects,
      repoInfoByProjectId: s.repoInfoByProjectId,
      collapsedProjects: s.collapsedProjects,
      activeWorkspacePath: s.activeWorkspacePath,
      tabsByWorkspace: s.tabsByWorkspace,
      projectFilterIds: s.projectFilterIds,
      sidebarWidth: s.sidebarWidth,
    })),
  );

  const [dragWidth, setDragWidth] = useState<number | null>(null);
  const dragCleanupRef = useRef<(() => void) | null>(null);

  useEffect(() => {
    return () => {
      dragCleanupRef.current?.();
    };
  }, []);

  const handleToggleSidebar = useCallback(() => {
    useAppStore.getState().toggleSidebar();
  }, []);

  const handleResetWidth = useCallback(() => {
    setDragWidth(null);
    useAppStore.getState().setSidebarWidth(DEFAULT_SIDEBAR_WIDTH);
  }, []);

  const handleResizeStart = useCallback(
    (e: ReactPointerEvent<HTMLDivElement>) => {
      e.preventDefault();
      const startX = e.clientX;
      const startWidth = dragWidth ?? sidebarWidth;
      const dynamicMax = Math.max(
        DEFAULT_SIDEBAR_WIDTH,
        Math.round(window.innerWidth * 0.48),
      );
      let rafId: number | null = null;
      let latestWidth = startWidth;

      const onPointerMove = (moveEv: PointerEvent) => {
        latestWidth = Math.min(
          dynamicMax,
          clampSidebarWidth(startWidth + (moveEv.clientX - startX)),
        );
        if (rafId === null) {
          rafId = window.requestAnimationFrame(() => {
            rafId = null;
            setDragWidth(latestWidth);
          });
        }
      };

      const cleanup = () => {
        if (rafId !== null) {
          window.cancelAnimationFrame(rafId);
          rafId = null;
        }
        window.removeEventListener("pointermove", onPointerMove);
        window.removeEventListener("pointerup", finish);
        window.removeEventListener("pointercancel", finish);
        document.body.style.cursor = "";
        document.body.style.userSelect = "";
        dragCleanupRef.current = null;
      };

      const finish = () => {
        cleanup();
        setDragWidth(null);
        useAppStore.getState().setSidebarWidth(latestWidth);
      };

      document.body.style.cursor = "col-resize";
      document.body.style.userSelect = "none";
      window.addEventListener("pointermove", onPointerMove);
      window.addEventListener("pointerup", finish);
      window.addEventListener("pointercancel", finish);
      dragCleanupRef.current = cleanup;
    },
    [dragWidth, sidebarWidth],
  );

  // No project checked in the filter = show every project.
  const visibleProjects = useMemo(() => {
    if (projectFilterIds.length === 0) return projects;
    const selected = new Set(projectFilterIds);
    const filtered = projects.filter((p) => selected.has(p.id));
    return filtered.length > 0 ? filtered : projects;
  }, [projects, projectFilterIds]);

  const effectiveWidth = dragWidth ?? sidebarWidth;

  return (
    <aside
      style={{ width: `${effectiveWidth}px`, maxWidth: "48%" }}
      className="relative flex h-full shrink-0 select-none flex-col border-r border-line-subtle bg-sidebar"
    >
      <div
        onPointerDown={handleResizeStart}
        onDoubleClick={handleResetWidth}
        title="Arraste para redimensionar a sidebar (duplo clique para restaurar)"
        className="absolute top-0 right-0 bottom-0 z-20 w-1.5 translate-x-1/2 cursor-col-resize transition-colors hover:bg-accent/40 active:bg-accent/60"
      />

      <div
        data-tauri-drag-region
        className="flex h-11 shrink-0 items-center justify-between gap-1 border-b border-line-subtle pl-[76px] pr-2.5"
      >
        <div
          data-tauri-drag-region
          className="flex min-w-0 items-center gap-1.5"
        >
          <button
            type="button"
            onClick={handleToggleSidebar}
            title="Ocultar sidebar (⌘B)"
            className="flex h-6 w-6 shrink-0 items-center justify-center rounded-md text-fg-muted transition hover:bg-surface-hover hover:text-fg"
          >
            <PanelLeft className="h-3.5 w-3.5" />
          </button>
          <span
            data-tauri-drag-region
            className="truncate text-xs font-semibold tracking-wide text-fg-secondary"
          >
            Orca Lite
          </span>
        </div>
        <div className="flex shrink-0 items-center gap-0.5">
          <button
            type="button"
            onClick={onOpenAgentHooksModal}
            title="Status de agentes (Hooks)"
            className="flex h-6 w-6 items-center justify-center rounded-md text-fg-muted transition hover:bg-surface-hover hover:text-fg"
          >
            <Bot className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            onClick={onOpenThemeModal}
            title="Alterar tema"
            className="flex h-6 w-6 items-center justify-center rounded-md text-fg-muted transition hover:bg-surface-hover hover:text-fg"
          >
            <Palette className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            onClick={onAddProject}
            title="Adicionar projeto (⌘O)"
            className="flex h-6 w-6 items-center justify-center rounded-md text-fg-muted transition hover:bg-surface-hover hover:text-fg"
          >
            <FolderPlus className="h-3.5 w-3.5" />
          </button>
        </div>
      </div>

      <div className="flex shrink-0 items-center justify-between pt-2.5 pr-3 pb-1 pl-4">
        <span className="text-[10px] font-semibold uppercase tracking-wider text-fg-muted">
          Projetos
        </span>
        <ProjectFilterMenu />
      </div>

      <div className="flex-1 space-y-1 overflow-y-auto px-2 pb-2.5">

        {projects.length === 0 ? (
          <div className="px-2 py-6 text-center text-xs text-fg-muted">
            Nenhum projeto adicionado ainda.
          </div>
        ) : (
          visibleProjects.map((project) => (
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

      <div className="border-t border-line-subtle p-2.5">
        <button
          type="button"
          onClick={onAddProject}
          className="flex w-full items-center justify-center gap-2 rounded-md border border-line bg-surface px-3 py-1.5 text-xs font-medium text-fg transition hover:border-accent-ring hover:bg-surface-hover"
        >
          <FolderPlus className="h-3.5 w-3.5 text-accent-icon" />
          Adicionar Projeto
        </button>
        <div className="mt-2 flex items-center justify-between px-1 text-[10px] text-fg-muted">
          <span>⌘T nova aba</span>
          <span>⌘W fechar</span>
          <span>⌘K limpar</span>
        </div>
      </div>
    </aside>
  );
});
