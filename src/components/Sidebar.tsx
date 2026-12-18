import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  ChevronDown,
  ChevronRight,
  FolderGit2,
  FolderOpen,
  FolderPlus,
  GitBranch,
  GitBranchPlus,
  GitFork,
  ListFilter,
  MoreHorizontal,
  RefreshCw,
  Rows2,
  Rows3,
  SmilePlus,
  Trash2,
} from "lucide-react";
import { useShallow } from "zustand/react/shallow";
import { aggregateWorkspaceSummaries } from "../lib/agentSignals";
import { formatTooltip } from "../lib/shortcuts";
import { useHorizontalResize } from "../lib/useHorizontalResize";
import {
  clampSidebarWidth,
  DEFAULT_SIDEBAR_WIDTH,
  getVisibleProjects,
  useAppStore,
} from "../store/useAppStore";
import { AgentStatusBadge } from "./AgentStatusBadge";
import { PROJECT_FILTER_BUTTON_ID } from "./ProjectFilterMenu";
import type {
  Project,
  RepoInfo,
  SidebarDensity,
  TerminalTab,
  WorktreeInfo,
} from "../types";

export { PROJECT_FILTER_BUTTON_ID };

const DENSITY_CLASSES: Record<
  SidebarDensity,
  {
    listContainer: string;
    projectRow: string;
    worktreeRow: string;
    worktreeLabel: string;
    newWorktreeRow: string;
  }
> = {
  compact: {
    listContainer: "py-0.5",
    projectRow: "h-[24px] gap-1.5 text-[12px]",
    worktreeRow: "h-[24px] gap-1.5 text-[12px]",
    worktreeLabel: "text-[11.5px]",
    newWorktreeRow: "h-[22px] gap-1.5 text-[11px]",
  },
  comfortable: {
    listContainer: "space-y-1.5 py-1.5",
    projectRow: "h-[30px] gap-2 text-[12.5px]",
    worktreeRow: "h-[28px] gap-2 text-[12px]",
    worktreeLabel: "text-[12px]",
    newWorktreeRow: "h-[26px] gap-2 text-[11.5px]",
  },
};

interface SidebarProps {
  onAddProject: () => void;
  onOpenEmojiPicker: (project: Project) => void;
  onOpenCreateWorktree: (project: Project) => void;
  onOpenRemoveWorktree: (project: Project, worktree: WorktreeInfo) => void;
}

interface WorkspaceStatusSlotProps {
  workspacePath: string;
  rolledUpPaths?: string[];
  tabCount: number;
  hideBadgeOnHover: boolean;
  hideCountOnHover?: boolean;
}

const WorkspaceStatusSlot = memo(function WorkspaceStatusSlot({
  workspacePath,
  rolledUpPaths,
  tabCount,
  hideBadgeOnHover,
  hideCountOnHover = true,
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
      <span
        className={`rounded-[2px] bg-badge px-1 py-px font-mono text-[10px] leading-tight text-fg-muted ${
          hideCountOnHover ? "group-hover:hidden" : ""
        }`}
      >
        {tabCount}
      </span>
    );
  }

  return null;
});

interface ProjectActionMenuProps {
  onRefresh: () => void;
  onChangeIcon: () => void;
  onRemove: () => void;
  onOpenChange: (open: boolean) => void;
}

const MENU_ESTIMATED_HEIGHT = 112;

const ProjectActionMenu = memo(function ProjectActionMenu({
  onRefresh,
  onChangeIcon,
  onRemove,
  onOpenChange,
}: ProjectActionMenuProps) {
  const [open, setOpen] = useState(false);
  const [coords, setCoords] = useState<{
    right: number;
    top?: number;
    bottom?: number;
  } | null>(null);
  const buttonRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);

  const close = useCallback(() => {
    setOpen(false);
    setCoords(null);
    onOpenChange(false);
  }, [onOpenChange]);

  const toggle = useCallback(
    (e: React.MouseEvent<HTMLButtonElement>) => {
      e.stopPropagation();
      if (open) {
        close();
        return;
      }
      const rect = e.currentTarget.getBoundingClientRect();
      const openUpward =
        window.innerHeight - rect.bottom < MENU_ESTIMATED_HEIGHT &&
        rect.top > MENU_ESTIMATED_HEIGHT;
      setCoords(
        openUpward
          ? {
              right: Math.max(8, window.innerWidth - rect.right),
              bottom: window.innerHeight - rect.top + 4,
            }
          : {
              right: Math.max(8, window.innerWidth - rect.right),
              top: rect.bottom + 4,
            },
      );
      setOpen(true);
      onOpenChange(true);
    },
    [close, onOpenChange, open],
  );

  useEffect(() => {
    if (!open) return;

    const onPointerDown = (e: PointerEvent) => {
      const target = e.target as Node;
      if (
        !buttonRef.current?.contains(target) &&
        !menuRef.current?.contains(target)
      ) {
        close();
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      close();
    };
    const onScrollOrResize = () => close();

    document.addEventListener("pointerdown", onPointerDown, true);
    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("resize", onScrollOrResize);
    window.addEventListener("scroll", onScrollOrResize, true);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown, true);
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("resize", onScrollOrResize);
      window.removeEventListener("scroll", onScrollOrResize, true);
    };
  }, [open, close]);

  return (
    <>
      <button
        ref={buttonRef}
        type="button"
        onClick={toggle}
        title="Project options"
        aria-haspopup="menu"
        aria-expanded={open}
        className={`rounded-[3px] p-0.5 transition ${
          open
            ? "bg-surface-hover text-fg"
            : "text-fg-muted hover:bg-surface-hover hover:text-fg"
        }`}
      >
        <MoreHorizontal className="h-3.5 w-3.5" />
      </button>

      {open &&
        coords &&
        createPortal(
          <div
            ref={menuRef}
            role="menu"
            onClick={(e) => e.stopPropagation()}
            style={{
              position: "fixed",
              right: coords.right,
              top: coords.top,
              bottom: coords.bottom,
            }}
            className="z-50 w-44 select-none rounded-[4px] border border-line bg-surface py-1 text-[12px] shadow-xl"
          >
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                close();
                onRefresh();
              }}
              className="flex w-full items-center gap-2 px-3 py-1 text-left text-fg transition hover:bg-list-active hover:text-list-active-fg"
            >
              <RefreshCw className="h-3.5 w-3.5 opacity-80" />
              <span>Refresh Git Status</span>
            </button>
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                close();
                onChangeIcon();
              }}
              className="flex w-full items-center gap-2 px-3 py-1 text-left text-fg transition hover:bg-list-active hover:text-list-active-fg"
            >
              <SmilePlus className="h-3.5 w-3.5 text-amber-500" />
              <span>Change Icon...</span>
            </button>
            <div className="my-1 border-t border-line-subtle" />
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                close();
                onRemove();
              }}
              className="flex w-full items-center gap-2 px-3 py-1 text-left text-danger-text transition hover:bg-danger-soft"
            >
              <Trash2 className="h-3.5 w-3.5" />
              <span>Remove Folder</span>
            </button>
          </div>,
          document.body,
        )}
    </>
  );
});

interface ProjectItemProps {
  project: Project;
  repoInfo: RepoInfo | undefined;
  isExpanded: boolean;
  density: SidebarDensity;
  visibleProjectCount: number;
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
  density,
  visibleProjectCount,
  activeWorkspacePath,
  tabsByWorkspace,
  onOpenEmojiPicker,
  onOpenCreateWorktree,
  onOpenRemoveWorktree,
}: ProjectItemProps) {
  const densityClasses = DENSITY_CLASSES[density];
  const isGit = repoInfo?.isGitRepo ?? false;
  const mainWorktree = useMemo(
    () =>
      repoInfo?.worktrees.find((wt) => wt.path === project.path) ??
      repoInfo?.worktrees.find((wt) => wt.isMain),
    [project.path, repoInfo?.worktrees],
  );
  const extraWorktrees = useMemo(
    () =>
      (repoInfo?.worktrees ?? []).filter(
        (wt) => !wt.isMain && wt.path !== project.path,
      ),
    [project.path, repoInfo?.worktrees],
  );
  const mainTabCount = tabsByWorkspace[project.path]?.length ?? 0;
  const allWorkspacePaths = useMemo(
    () => [project.path, ...extraWorktrees.map((wt) => wt.path)],
    [extraWorktrees, project.path],
  );
  const collapsedTotalTabs = useMemo(
    () =>
      isGit && !isExpanded
        ? allWorkspacePaths.reduce(
            (sum, wsPath) => sum + (tabsByWorkspace[wsPath]?.length ?? 0),
            0,
          )
        : mainTabCount,
    [allWorkspacePaths, isExpanded, isGit, mainTabCount, tabsByWorkspace],
  );
  const collapsedWorkspacePaths =
    isGit && !isExpanded ? allWorkspacePaths : undefined;
  const isMainActive = activeWorkspacePath === project.path;
  const isHeaderActive = isGit
    ? !isExpanded &&
      activeWorkspacePath !== null &&
      allWorkspacePaths.includes(activeWorkspacePath)
    : isMainActive;
  const baseWorktreeLabel =
    mainWorktree?.branch ||
    repoInfo?.currentBranch ||
    (mainWorktree?.isDetached ? `detached @ ${mainWorktree.head}` : "HEAD");

  const [menuOpen, setMenuOpen] = useState(false);

  const {
    selectWorkspace,
    toggleProjectCollapsed,
    refreshProjectGit,
    removeProject,
    showShortcutHint,
  } = useAppStore.getState();

  const handleSelectWorkspace = useCallback(
    (targetPath: string) => {
      if (targetPath !== activeWorkspacePath) {
        if (
          activeWorkspacePath !== null &&
          allWorkspacePaths.includes(activeWorkspacePath)
        ) {
          if (allWorkspacePaths.length > 1) {
            showShortcutHint("worktreeNav");
          }
        } else if (visibleProjectCount > 1) {
          showShortcutHint("projectNav");
        }
      }
      selectWorkspace(targetPath);
    },
    [
      activeWorkspacePath,
      allWorkspacePaths,
      selectWorkspace,
      showShortcutHint,
      visibleProjectCount,
    ],
  );

  const handleRefresh = useCallback(() => {
    void refreshProjectGit(project.id);
  }, [project.id, refreshProjectGit]);

  const handleChangeIcon = useCallback(() => {
    onOpenEmojiPicker(project);
  }, [onOpenEmojiPicker, project]);

  const handleRemove = useCallback(() => {
    void removeProject(project.id);
  }, [project.id, removeProject]);

  return (
    <div>
      <div
        data-active-workspace={isHeaderActive ? "true" : undefined}
        onClick={() =>
          isGit
            ? toggleProjectCollapsed(project.id)
            : handleSelectWorkspace(project.path)
        }
        title={project.path}
        className={`group flex cursor-pointer items-center pr-2 pl-2 transition-colors ${densityClasses.projectRow} ${
          isHeaderActive
            ? "bg-list-active text-list-active-fg"
            : menuOpen
              ? "bg-surface-hover text-fg"
              : "text-fg hover:bg-surface-hover"
        }`}
      >
        <button
          type="button"
          onClick={(e) => {
            e.stopPropagation();
            toggleProjectCollapsed(project.id);
          }}
          className={`flex h-4 w-4 shrink-0 items-center justify-center text-fg-muted hover:text-fg ${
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
            project.emoji ? "Change project emoji" : "Pick project emoji"
          }
          className="flex h-4 w-4 shrink-0 items-center justify-center rounded-[2px] transition hover:bg-surface-hover"
        >
          {project.emoji ? (
            <span className="text-[13px] leading-none">{project.emoji}</span>
          ) : isGit ? (
            <FolderGit2 className="h-3.5 w-3.5 text-accent-icon" />
          ) : (
            <FolderOpen className="h-3.5 w-3.5 text-fg-muted" />
          )}
        </button>

        <span className="min-w-0 flex-1 truncate leading-tight">
          {project.name}
        </span>

        {(!isGit || !isExpanded) && !menuOpen && (
          <WorkspaceStatusSlot
            workspacePath={project.path}
            rolledUpPaths={collapsedWorkspacePaths}
            tabCount={collapsedTotalTabs}
            hideBadgeOnHover={true}
          />
        )}

        <div
          className={`shrink-0 items-center gap-0.5 ${
            menuOpen ? "flex" : "hidden group-hover:flex"
          }`}
        >
          {isGit && (
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                onOpenCreateWorktree(project);
              }}
              title="New Git Worktree"
              className="rounded-[3px] p-0.5 text-fg-muted hover:bg-surface-hover hover:text-fg"
            >
              <GitBranchPlus className="h-3.5 w-3.5" />
            </button>
          )}
          <ProjectActionMenu
            onRefresh={handleRefresh}
            onChangeIcon={handleChangeIcon}
            onRemove={handleRemove}
            onOpenChange={setMenuOpen}
          />
        </div>
      </div>

      {isGit && isExpanded && (
        <div className="relative">
          {/* VS Code tree vertical indent guide */}
          <span
            aria-hidden="true"
            className="pointer-events-none absolute top-0 bottom-0 left-[15px] w-px bg-line-subtle"
          />

          <div
            data-active-workspace={isMainActive ? "true" : undefined}
            onClick={() => handleSelectWorkspace(project.path)}
            title={`Root worktree — ${project.path}`}
            className={`group flex cursor-pointer items-center pr-2 pl-7 transition-colors ${densityClasses.worktreeRow} ${
              isMainActive
                ? "bg-list-active text-list-active-fg"
                : "text-fg-secondary hover:bg-surface-hover hover:text-fg"
            }`}
          >
            <GitBranch
              className={`h-3 w-3 shrink-0 ${
                isMainActive ? "text-list-active-fg" : "text-accent-icon"
              }`}
            />
            <span
              className={`min-w-0 flex-1 truncate font-mono ${densityClasses.worktreeLabel}`}
            >
              {baseWorktreeLabel}
            </span>
            <span
              className={`shrink-0 rounded-[2px] px-1 py-px text-[9px] font-medium ${
                isMainActive
                  ? "bg-white/15 text-list-active-fg"
                  : "bg-badge text-fg-muted"
              }`}
            >
              root
            </span>
            <WorkspaceStatusSlot
              workspacePath={project.path}
              tabCount={mainTabCount}
              hideBadgeOnHover={false}
              hideCountOnHover={false}
            />
          </div>

          {extraWorktrees.map((wt) => {
            const isActive = activeWorkspacePath === wt.path;
            const wtTabCount = tabsByWorkspace[wt.path]?.length ?? 0;
            const label =
              wt.branch || (wt.isDetached ? `detached @ ${wt.head}` : wt.path);

            return (
              <div
                key={wt.path}
                data-active-workspace={isActive ? "true" : undefined}
                onClick={() => handleSelectWorkspace(wt.path)}
                title={wt.path}
                className={`group flex cursor-pointer items-center pr-2 pl-7 transition-colors ${densityClasses.worktreeRow} ${
                  isActive
                    ? "bg-list-active text-list-active-fg"
                    : "text-fg-secondary hover:bg-surface-hover hover:text-fg"
                }`}
              >
                <GitFork
                  className={`h-3 w-3 shrink-0 ${
                    isActive ? "text-list-active-fg" : "text-worktree-icon"
                  }`}
                />
                <span
                  className={`min-w-0 flex-1 truncate font-mono ${densityClasses.worktreeLabel}`}
                >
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
                  title="Remove worktree"
                  className="hidden rounded-[3px] p-0.5 text-fg-muted hover:bg-danger-soft hover:text-danger-text group-hover:block"
                >
                  <Trash2 className="h-3 w-3" />
                </button>
              </div>
            );
          })}

          <button
            type="button"
            onClick={() => onOpenCreateWorktree(project)}
            className={`flex w-full items-center pr-2 pl-7 text-fg-muted transition-colors hover:bg-surface-hover hover:text-fg ${densityClasses.newWorktreeRow}`}
          >
            <GitBranchPlus className="h-3 w-3" />
            <span>New worktree...</span>
          </button>
        </div>
      )}
    </div>
  );
});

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
    projectFilterIds,
    sidebarWidth,
    sidebarDensity,
    keybindings,
  } = useAppStore(
    useShallow((s) => ({
      projects: s.projects,
      repoInfoByProjectId: s.repoInfoByProjectId,
      collapsedProjects: s.collapsedProjects,
      activeWorkspacePath: s.activeWorkspacePath,
      tabsByWorkspace: s.tabsByWorkspace,
      projectFilterIds: s.projectFilterIds,
      sidebarWidth: s.sidebarWidth,
      sidebarDensity: s.sidebarDensity,
      keybindings: s.keybindings,
    })),
  );

  const [sectionOpen, setSectionOpen] = useState(true);
  const sidebarRef = useRef<HTMLElement | null>(null);
  const listRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!sectionOpen || !activeWorkspacePath) return;
    const activeEl = listRef.current?.querySelector<HTMLElement>(
      '[data-active-workspace="true"]',
    );
    activeEl?.scrollIntoView({ block: "nearest" });
  }, [activeWorkspacePath, sectionOpen]);

  const clampDragWidth = useCallback((rawWidth: number) => {
    const dynamicMax = Math.max(
      DEFAULT_SIDEBAR_WIDTH,
      Math.round(window.innerWidth * 0.48),
    );
    return Math.min(dynamicMax, clampSidebarWidth(rawWidth));
  }, []);

  const commitSidebarWidth = useCallback((width: number) => {
    useAppStore.getState().setSidebarWidth(width);
  }, []);

  const resizeHandlers = useHorizontalResize({
    targetRef: sidebarRef,
    edge: "right",
    clampWidth: clampDragWidth,
    onCommit: commitSidebarWidth,
  });

  const handleResetWidth = useCallback(() => {
    useAppStore.getState().setSidebarWidth(DEFAULT_SIDEBAR_WIDTH);
  }, []);

  const handleOpenFilter = useCallback(() => {
    useAppStore.getState().showShortcutHint("openProjectFilter");
    document.getElementById(PROJECT_FILTER_BUTTON_ID)?.click();
  }, []);

  const handleAddProjectClick = useCallback(() => {
    useAppStore.getState().showShortcutHint("addProject");
    onAddProject();
  }, [onAddProject]);

  const handleToggleDensity = useCallback(() => {
    useAppStore.getState().toggleSidebarDensity();
  }, []);

  const isComfortable = sidebarDensity === "comfortable";
  const densityClasses = DENSITY_CLASSES[sidebarDensity];

  // No project checked in the filter = show every project.
  const visibleProjects = useMemo(
    () => getVisibleProjects(projects, projectFilterIds),
    [projects, projectFilterIds],
  );

  const filterCount = projectFilterIds.length;

  return (
    <aside
      ref={sidebarRef}
      style={{ width: `${sidebarWidth}px`, maxWidth: "48%" }}
      className="relative flex h-full shrink-0 select-none flex-col border-r border-line-subtle bg-sidebar"
    >
      {/* VS Code 4px drag sash on the right border */}
      <div
        {...resizeHandlers}
        onDoubleClick={handleResetWidth}
        title="Drag to resize sidebar (double-click to reset)"
        className="absolute top-0 right-0 bottom-0 z-20 w-1 translate-x-1/2 cursor-col-resize transition-colors hover:bg-accent active:bg-accent"
      />

      {/* Side Bar View Title ("EXPLORER") */}
      <div className="flex h-[38px] shrink-0 items-center justify-between pr-2 pl-4">
        <span className="text-[11px] font-normal uppercase tracking-[0.06em] text-fg-secondary">
          Explorer
        </span>
        <div className="flex items-center gap-1">
          <button
            type="button"
            onClick={handleToggleDensity}
            aria-pressed={isComfortable}
            title={
              isComfortable
                ? "Explorer spacing: Comfortable (switch to Compact)"
                : "Explorer spacing: Compact (switch to Comfortable)"
            }
            className={`flex h-7 w-7 items-center justify-center rounded-[4px] transition hover:bg-surface-hover ${
              isComfortable
                ? "bg-surface-hover text-fg"
                : "text-fg-muted hover:text-fg"
            }`}
          >
            {isComfortable ? (
              <Rows2 className="h-[17px] w-[17px]" />
            ) : (
              <Rows3 className="h-[17px] w-[17px]" />
            )}
          </button>
          <button
            type="button"
            onClick={handleOpenFilter}
            title={formatTooltip("Filter projects", "openProjectFilter", keybindings)}
            className={`flex h-7 items-center justify-center gap-1 rounded-[4px] px-1.5 transition hover:bg-surface-hover ${
              filterCount > 0 ? "text-accent-text" : "text-fg-muted hover:text-fg"
            }`}
          >
            <ListFilter className="h-[17px] w-[17px]" />
            {filterCount > 0 && (
              <span className="font-mono text-[11.5px] leading-none">
                {filterCount}
              </span>
            )}
          </button>
          <button
            type="button"
            onClick={handleAddProjectClick}
            title={formatTooltip("Open Project Folder", "addProject", keybindings)}
            className="flex h-7 w-7 items-center justify-center rounded-[4px] text-fg-muted transition hover:bg-surface-hover hover:text-fg"
          >
            <FolderPlus className="h-[17px] w-[17px]" />
          </button>
        </div>
      </div>

      {/* Collapsible VS Code Accordion Section Header */}
      <div className="group/section flex h-[22px] shrink-0 items-center justify-between border-t border-line-subtle pr-2 pl-1">
        <button
          type="button"
          onClick={() => setSectionOpen((v) => !v)}
          className="flex min-w-0 flex-1 items-center gap-0.5 text-left text-[11px] font-bold uppercase tracking-[0.04em] text-fg"
        >
          {sectionOpen ? (
            <ChevronDown className="h-3.5 w-3.5 shrink-0" />
          ) : (
            <ChevronRight className="h-3.5 w-3.5 shrink-0" />
          )}
          <span className="truncate">Workspaces</span>
          {projects.length > 0 && (
            <span className="ml-1.5 font-mono text-[10px] font-normal text-fg-muted">
              {filterCount > 0
                ? `${visibleProjects.length}/${projects.length}`
                : projects.length}
            </span>
          )}
        </button>
      </div>

      {sectionOpen && (
        <div
          ref={listRef}
          className={`flex-1 overflow-y-auto ${densityClasses.listContainer}`}
        >
          {projects.length === 0 ? (
            <div className="space-y-3 px-4 py-4 text-[12px] text-fg-muted">
              <p className="leading-relaxed">
                You have not yet opened a project folder.
              </p>
              <button
                type="button"
                onClick={handleAddProjectClick}
                className="flex w-full items-center justify-center gap-1.5 rounded-[2px] bg-accent px-3 py-1.5 text-[12px] font-medium text-accent-fg transition hover:bg-accent-hover"
              >
                Open Folder
              </button>
            </div>
          ) : (
            visibleProjects.map((project) => (
              <ProjectItem
                key={project.id}
                project={project}
                repoInfo={repoInfoByProjectId[project.id]}
                isExpanded={!collapsedProjects[project.id]}
                density={sidebarDensity}
                visibleProjectCount={visibleProjects.length}
                activeWorkspacePath={activeWorkspacePath}
                tabsByWorkspace={tabsByWorkspace}
                onOpenEmojiPicker={onOpenEmojiPicker}
                onOpenCreateWorktree={onOpenCreateWorktree}
                onOpenRemoveWorktree={onOpenRemoveWorktree}
              />
            ))
          )}
        </div>
      )}
    </aside>
  );
});
