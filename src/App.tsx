import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { PanelLeft, Plus, Terminal } from "lucide-react";
import { TauriEvent } from "@tauri-apps/api/event";
import { useShallow } from "zustand/react/shallow";
import { AgentHooksModal } from "./components/AgentHooksModal";
import { CreateWorktreeModal } from "./components/CreateWorktreeModal";
import { EmptyState } from "./components/EmptyState";
import { GitPanel } from "./components/GitPanel";
import { ProjectEmojiModal } from "./components/ProjectEmojiModal";
import { RemoveWorktreeModal } from "./components/RemoveWorktreeModal";
import { PROJECT_FILTER_BUTTON_ID, Sidebar } from "./components/Sidebar";
import { TabBar } from "./components/TabBar";
import { TerminalViewport } from "./components/TerminalViewport";
import { ThemeModal } from "./components/ThemeModal";
import { Toast } from "./components/Toast";
import { baseName, shellEscapePath } from "./lib/paths";
import { matchGlobalShortcut } from "./lib/shortcuts";
import { pickFolder, subscribeTauriEvent } from "./lib/tauri";
import { terminalSessions } from "./lib/terminalSessions";
import { useAppStore } from "./store/useAppStore";
import type {
  AgentHookEvent,
  Project,
  TerminalTab,
  WorktreeInfo,
} from "./types";

const EMPTY_TABS: TerminalTab[] = [];

export function App() {
  const {
    initialized,
    projects,
    repoInfoByProjectId,
    activeWorkspacePath,
    tabsByWorkspace,
    activeTabByWorkspace,
    sidebarCollapsed,
  } = useAppStore(
    useShallow((s) => ({
      initialized: s.initialized,
      projects: s.projects,
      repoInfoByProjectId: s.repoInfoByProjectId,
      activeWorkspacePath: s.activeWorkspacePath,
      tabsByWorkspace: s.tabsByWorkspace,
      activeTabByWorkspace: s.activeTabByWorkspace,
      sidebarCollapsed: s.sidebarCollapsed,
    })),
  );

  const [themeModalOpen, setThemeModalOpen] = useState(false);
  const [agentHooksModalOpen, setAgentHooksModalOpen] = useState(false);
  const [gitPanelOpen, setGitPanelOpen] = useState(false);
  const [gitPanelExpanded, setGitPanelExpanded] = useState(false);
  const [emojiProject, setEmojiProject] = useState<Project | null>(null);
  const [createWtProject, setCreateWtProject] = useState<Project | null>(null);
  const [removeWtTarget, setRemoveWtTarget] = useState<{
    project: Project;
    worktree: WorktreeInfo;
  } | null>(null);

  const modalOpenRef = useRef(false);
  modalOpenRef.current =
    themeModalOpen ||
    agentHooksModalOpen ||
    emojiProject !== null ||
    createWtProject !== null ||
    removeWtTarget !== null;

  useEffect(() => {
    if (!initialized) {
      useAppStore.getState().hydrate();
    }
  }, [initialized]);

  const handleAddProject = useCallback(async () => {
    const folder = await pickFolder();
    if (folder) {
      await useAppStore.getState().addProject(folder);
    }
  }, []);

  const handleOpenThemeModal = useCallback(() => {
    setThemeModalOpen(true);
  }, []);

  const handleCloseThemeModal = useCallback(() => {
    setThemeModalOpen(false);
  }, []);

  const handleOpenAgentHooksModal = useCallback(() => {
    setAgentHooksModalOpen(true);
  }, []);

  const handleCloseAgentHooksModal = useCallback(() => {
    setAgentHooksModalOpen(false);
  }, []);

  const handleOpenEmojiPicker = useCallback((project: Project) => {
    setEmojiProject(project);
  }, []);

  const handleOpenCreateWorktree = useCallback((project: Project) => {
    setCreateWtProject(project);
  }, []);

  const handleOpenRemoveWorktree = useCallback(
    (project: Project, worktree: WorktreeInfo) => {
      setRemoveWtTarget({ project, worktree });
    },
    [],
  );

  const handleCloseEmojiModal = useCallback(() => {
    setEmojiProject(null);
  }, []);

  const handleCloseCreateModal = useCallback(() => {
    setCreateWtProject(null);
  }, []);

  const handleCloseRemoveModal = useCallback(() => {
    setRemoveWtTarget(null);
  }, []);

  const handleCloseGitPanel = useCallback(() => {
    setGitPanelOpen(false);
    setGitPanelExpanded(false);
  }, []);

  const handleToggleGitPanelExpand = useCallback(() => {
    setGitPanelExpanded((prev) => !prev);
  }, []);

  const handleToggleSidebar = useCallback(() => {
    useAppStore.getState().toggleSidebar();
  }, []);

  // Listen for structured lifecycle events emitted by Rust's local agent hook server.
  useEffect(
    () =>
      subscribeTauriEvent<AgentHookEvent>(
        "agent-status",
        (payload) => terminalSessions.handleHookEvent(payload),
        "Failed to listen for agent status events",
      ),
    [],
  );

  // Files dropped on the window are pasted into the visible terminal as escaped paths,
  // like native macOS terminals (Claude Code reads dropped screenshots this way).
  // Tauri intercepts native file drops, so HTML drop events never see them.
  useEffect(
    () =>
      subscribeTauriEvent<{ paths: string[] }>(
        TauriEvent.DRAG_DROP,
        ({ paths }) => {
          if (modalOpenRef.current || paths.length === 0) return;
          terminalSessions.pasteIntoActive(
            `${paths.map(shellEscapePath).join(" ")} `,
          );
        },
        "Failed to listen for file drops",
      ),
    [],
  );

  // Single capture-phase shortcut listener intercepts global Cmd shortcuts
  // before xterm receives them, without coupling to xterm internals.
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (modalOpenRef.current) return;

      const shortcut = matchGlobalShortcut(e);
      if (!shortcut) return;

      const target = e.target as HTMLElement | null;
      const inFormControl =
        target !== null &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.tagName === "SELECT") &&
        !target.closest(".xterm");
      if (inFormControl) return;

      const store = useAppStore.getState();

      if (shortcut.type === "addProject") {
        e.preventDefault();
        e.stopPropagation();
        handleAddProject();
        return;
      }

      if (shortcut.type === "openProjectFilter") {
        // A programmatic click (detail 0) opens the menu with the project list expanded.
        const button = document.getElementById(PROJECT_FILTER_BUTTON_ID);
        if (button) {
          e.preventDefault();
          e.stopPropagation();
          button.click();
        }
        return;
      }

      if (shortcut.type === "toggleSidebar") {
        e.preventDefault();
        e.stopPropagation();
        store.toggleSidebar();
        return;
      }

      if (
        shortcut.type === "zoomIn" ||
        shortcut.type === "zoomOut" ||
        shortcut.type === "zoomReset"
      ) {
        e.preventDefault();
        e.stopPropagation();
        store.zoomTerminal(
          shortcut.type === "zoomIn" ? 1 : shortcut.type === "zoomOut" ? -1 : 0,
        );
        return;
      }

      const wsPath = store.activeWorkspacePath;
      if (!wsPath) return;

      switch (shortcut.type) {
        case "newTab":
          e.preventDefault();
          e.stopPropagation();
          store.createTab(wsPath);
          break;
        case "closeTab": {
          const activeTabId = store.activeTabByWorkspace[wsPath];
          if (activeTabId) {
            e.preventDefault();
            e.stopPropagation();
            store.closeTab(wsPath, activeTabId);
          }
          break;
        }
        case "prevTab":
          e.preventDefault();
          e.stopPropagation();
          store.cycleActiveWorkspaceTab(-1);
          break;
        case "nextTab":
          e.preventDefault();
          e.stopPropagation();
          store.cycleActiveWorkspaceTab(1);
          break;
        case "selectTab":
          e.preventDefault();
          e.stopPropagation();
          store.selectActiveWorkspaceTabByIndex(shortcut.index);
          break;
      }
    };

    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [handleAddProject]);

  const activeWorkspaceMeta = useMemo(() => {
    if (!activeWorkspacePath) return null;

    for (const project of projects) {
      const repoInfo = repoInfoByProjectId[project.id];
      if (project.path === activeWorkspacePath) {
        return {
          projectId: project.id,
          name: project.name,
          emoji: project.emoji ?? null,
          branch: repoInfo?.currentBranch ?? null,
          isGitRepo: Boolean(repoInfo?.isGitRepo),
        };
      }
      const wt = repoInfo?.worktrees.find(
        (w) => w.path === activeWorkspacePath,
      );
      if (wt) {
        return {
          projectId: project.id,
          name: project.name,
          emoji: project.emoji ?? null,
          branch: wt.branch ?? (wt.isDetached ? wt.head : null),
          isGitRepo: true,
        };
      }
    }

    return {
      projectId: null,
      name: baseName(activeWorkspacePath),
      emoji: null,
      branch: null,
      isGitRepo: false,
    };
  }, [activeWorkspacePath, projects, repoInfoByProjectId]);

  const activeProjectId = activeWorkspaceMeta?.projectId ?? null;

  const handleRefreshActiveRepo = useCallback(() => {
    if (activeProjectId) {
      void useAppStore.getState().refreshProjectGit(activeProjectId);
    }
  }, [activeProjectId]);

  const handleToggleGitPanel = useCallback(() => {
    setGitPanelOpen((prev) => {
      const next = !prev;
      if (next && activeProjectId) {
        void useAppStore.getState().refreshProjectGit(activeProjectId);
      } else if (!next) {
        setGitPanelExpanded(false);
      }
      return next;
    });
  }, [activeProjectId]);

  const showGitPanel =
    gitPanelOpen &&
    Boolean(activeWorkspacePath) &&
    Boolean(activeWorkspaceMeta?.isGitRepo);
  const hideTerminalForGit = showGitPanel && gitPanelExpanded;

  const activeWorkspaceTabs = activeWorkspacePath
    ? (tabsByWorkspace[activeWorkspacePath] ?? EMPTY_TABS)
    : EMPTY_TABS;
  const activeTabId = activeWorkspacePath
    ? (activeTabByWorkspace[activeWorkspacePath] ?? null)
    : null;
  const activeTab =
    activeWorkspaceTabs.find((t) => t.id === activeTabId) ?? null;

  if (!initialized) {
    return (
      <div className="flex h-full w-full items-center justify-center bg-app text-xs text-fg-muted">
        Carregando...
      </div>
    );
  }

  return (
    <div className="flex h-full w-full overflow-hidden bg-app text-fg">
      {!sidebarCollapsed && (
        <Sidebar
          onAddProject={handleAddProject}
          onOpenThemeModal={handleOpenThemeModal}
          onOpenAgentHooksModal={handleOpenAgentHooksModal}
          onOpenEmojiPicker={handleOpenEmojiPicker}
          onOpenCreateWorktree={handleOpenCreateWorktree}
          onOpenRemoveWorktree={handleOpenRemoveWorktree}
        />
      )}

      <main className="relative flex min-w-0 flex-1 flex-col bg-app">
        {!activeWorkspacePath ? (
          <>
            {sidebarCollapsed && (
              <div
                data-tauri-drag-region
                className="flex h-11 shrink-0 items-center border-b border-line-subtle bg-header pl-[76px] pr-2"
              >
                <button
                  type="button"
                  onClick={handleToggleSidebar}
                  title="Mostrar sidebar (⌘B)"
                  className="flex h-6 w-6 items-center justify-center rounded-md text-fg-muted transition hover:bg-surface-hover hover:text-fg"
                >
                  <PanelLeft className="h-3.5 w-3.5" />
                </button>
              </div>
            )}
            <EmptyState onAddProject={handleAddProject} />
          </>
        ) : (
          <>
            <TabBar
              workspaceName={activeWorkspaceMeta?.name ?? ""}
              workspaceEmoji={activeWorkspaceMeta?.emoji ?? null}
              workspacePath={activeWorkspacePath}
              branchName={activeWorkspaceMeta?.branch ?? null}
              sidebarCollapsed={sidebarCollapsed}
              onToggleSidebar={handleToggleSidebar}
              gitPanelOpen={showGitPanel}
              onToggleGitPanel={handleToggleGitPanel}
              tabs={activeWorkspaceTabs}
              activeTabId={activeTabId}
            />

            <div className="relative flex min-h-0 flex-1 overflow-hidden">
              {!hideTerminalForGit && (
                <div className="relative min-h-0 min-w-0 flex-1">
                  {activeTab ? (
                    <TerminalViewport tab={activeTab} />
                  ) : (
                    <div className="flex h-full w-full flex-col items-center justify-center gap-3 text-xs text-fg-muted">
                      <Terminal className="h-7 w-7 text-fg-muted" />
                      <p>Nenhuma aba de terminal aberta neste workspace.</p>
                      <button
                        type="button"
                        onClick={() =>
                          useAppStore.getState().createTab(activeWorkspacePath)
                        }
                        className="inline-flex items-center gap-1.5 rounded-lg bg-accent-soft px-3 py-1.5 font-medium text-accent-text transition hover:bg-accent-soft-hover"
                      >
                        <Plus className="h-3.5 w-3.5" />
                        Abrir terminal (⌘T)
                      </button>
                    </div>
                  )}
                </div>
              )}

              {showGitPanel && (
                <GitPanel
                  workspacePath={activeWorkspacePath}
                  branchName={activeWorkspaceMeta?.branch ?? null}
                  expanded={gitPanelExpanded}
                  onToggleExpand={handleToggleGitPanelExpand}
                  onRefreshRepo={handleRefreshActiveRepo}
                  onClose={handleCloseGitPanel}
                />
              )}
            </div>
          </>
        )}

        <Toast />
      </main>

      {themeModalOpen && <ThemeModal onClose={handleCloseThemeModal} />}

      {agentHooksModalOpen && (
        <AgentHooksModal onClose={handleCloseAgentHooksModal} />
      )}

      {emojiProject && (
        <ProjectEmojiModal
          project={emojiProject}
          onClose={handleCloseEmojiModal}
          onSelect={(emoji) => {
            useAppStore.getState().setProjectEmoji(emojiProject.id, emoji);
          }}
        />
      )}

      {createWtProject && (
        <CreateWorktreeModal
          project={createWtProject}
          worktreesDir={
            repoInfoByProjectId[createWtProject.id]?.worktreesDir ?? null
          }
          onClose={handleCloseCreateModal}
          onCreate={async (branchName, baseRef) => {
            await useAppStore
              .getState()
              .createWorktree(createWtProject.id, branchName, baseRef);
          }}
        />
      )}

      {removeWtTarget && (
        <RemoveWorktreeModal
          project={removeWtTarget.project}
          worktree={removeWtTarget.worktree}
          onClose={handleCloseRemoveModal}
          onConfirm={async (force, deleteBranch) => {
            await useAppStore.getState().removeWorktree({
              projectId: removeWtTarget.project.id,
              worktreePath: removeWtTarget.worktree.path,
              force,
              deleteBranch,
              branchName: removeWtTarget.worktree.branch,
            });
          }}
        />
      )}
    </div>
  );
}

export default App;
