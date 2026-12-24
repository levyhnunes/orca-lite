import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Plus, Terminal } from "lucide-react";
import { TauriEvent } from "@tauri-apps/api/event";
import { useShallow } from "zustand/react/shallow";
import { ActivityBar } from "./components/ActivityBar";
import { AgentHooksModal } from "./components/AgentHooksModal";
import { CreateWorktreeModal } from "./components/CreateWorktreeModal";
import { EmptyState } from "./components/EmptyState";
import { GitPanel } from "./components/GitPanel";
import { ProjectEmojiModal } from "./components/ProjectEmojiModal";
import { PROJECT_FILTER_BUTTON_ID } from "./components/ProjectFilterMenu";
import { RemoveWorktreeModal } from "./components/RemoveWorktreeModal";
import { ShortcutsModal } from "./components/ShortcutsModal";
import { Sidebar } from "./components/Sidebar";
import { StatusBar } from "./components/StatusBar";
import { TabBar } from "./components/TabBar";
import { TerminalViewport } from "./components/TerminalViewport";
import { ThemeModal } from "./components/ThemeModal";
import { TitleBar } from "./components/TitleBar";
import { Toast } from "./components/Toast";
import { baseName, shellEscapePath } from "./lib/paths";
import { formatTooltip, matchGlobalShortcut } from "./lib/shortcuts";
import {
  gitProbeNonGitProjects,
  pickFolder,
  subscribeTauriEvent,
} from "./lib/tauri";
import { terminalSessions } from "./lib/terminalSessions";
import { useAppStore } from "./store/useAppStore";
import type {
  AgentHookEvent,
  AgentLaunchRequest,
  GitRepoUpdatedEvent,
  Project,
  TerminalTab,
  WorktreeInfo,
} from "./types";

const EMPTY_TABS: TerminalTab[] = [];

function workspaceBranchLabel(
  worktree: WorktreeInfo | undefined,
  currentBranch: string | null,
): string | null {
  if (worktree?.isDetached) {
    return `detached @ ${worktree.head}`;
  }
  return worktree?.branch ?? currentBranch;
}

function NewTerminalFallbackButton({
  workspacePath,
}: {
  workspacePath: string;
}) {
  const keybindings = useAppStore((s) => s.keybindings);
  return (
    <button
      type="button"
      onClick={() => {
        const store = useAppStore.getState();
        store.showShortcutHint("newTab");
        store.createTab(workspacePath);
      }}
      className="inline-flex items-center gap-1.5 rounded-[2px] bg-accent px-3 py-1.5 text-xs font-medium text-accent-fg transition hover:bg-accent-hover"
    >
      <Plus className="h-3.5 w-3.5" />
      {formatTooltip("New Terminal", "newTab", keybindings)}
    </button>
  );
}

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
  const [shortcutsModalOpen, setShortcutsModalOpen] = useState(false);
  const [gitPanelOpen, setGitPanelOpen] = useState(false);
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
    shortcutsModalOpen ||
    emojiProject !== null ||
    createWtProject !== null ||
    removeWtTarget !== null;

  const gitToggleRef = useRef<{ isGitRepo: boolean; toggle: () => void }>({
    isGitRepo: false,
    toggle: () => {},
  });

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

  const handleOpenShortcutsModal = useCallback(() => {
    setShortcutsModalOpen(true);
  }, []);

  const handleCloseShortcutsModal = useCallback(() => {
    setShortcutsModalOpen(false);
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

  // An agent's `orca-lite-msg send` or `open` asked for a new tab: add its project
  // if needed, open the tab in the background (focus stays put) and tell the user.
  useEffect(
    () =>
      subscribeTauriEvent<AgentLaunchRequest>(
        "agent-launch-requested",
        ({ tabId, workspacePath, agentName, title, command, sender }) => {
          void (async () => {
            const store = useAppStore.getState();
            const tabTitle = title || agentName;
            try {
              await store.ensureProjectForWorkspace(workspacePath);
            } catch (err) {
              console.error("Failed to add the project for a launched agent:", err);
            }
            store.addBackgroundTab(workspacePath, tabId, tabTitle);
            terminalSessions.spawnDetached(tabId, workspacePath, tabTitle, `${command}\r`);
            store.showToast(
              `${tabTitle} opened in a new tab for a message from ${sender}.`,
            );
          })();
        },
        "Failed to listen for agent launch requests",
      ),
    [],
  );

  // Listen for reactive Git metadata updates emitted by Rust's .git watcher.
  useEffect(
    () =>
      subscribeTauriEvent<GitRepoUpdatedEvent>(
        "git-repo-updated",
        ({ projectId, repoInfo }) => {
          useAppStore.getState().applyExternalRepoInfo(projectId, repoInfo);
        },
        "Failed to listen for git repository updates",
      ),
    [],
  );

  // Lightweight window-focus probe for non-Git projects so folders initialized
  // later with `git init` upgrade automatically without watching working trees.
  useEffect(() => {
    const onWindowFocus = () => {
      const {
        initialized: isInit,
        projects: currentProjects,
        repoInfoByProjectId: infoById,
      } = useAppStore.getState();
      if (!isInit) return;

      const nonGitProjects = currentProjects
        .filter((p) => infoById[p.id]?.isGitRepo === false)
        .map((p) => ({ projectId: p.id, path: p.path }));

      if (nonGitProjects.length === 0) return;

      void gitProbeNonGitProjects(nonGitProjects).catch((err) => {
        console.error("Failed to probe non-git projects:", err);
      });
    };

    window.addEventListener("focus", onWindowFocus);
    return () => window.removeEventListener("focus", onWindowFocus);
  }, []);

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

      const store = useAppStore.getState();
      const shortcut = matchGlobalShortcut(e, store.keybindings);
      if (!shortcut) return;

      const target = e.target as HTMLElement | null;
      const inFormControl =
        target !== null &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.tagName === "SELECT") &&
        !target.closest(".xterm");
      if (inFormControl) return;

      if (shortcut.type === "openShortcuts") {
        e.preventDefault();
        e.stopPropagation();
        setShortcutsModalOpen(true);
        return;
      }

      if (shortcut.type === "addProject") {
        e.preventDefault();
        e.stopPropagation();
        handleAddProject();
        return;
      }

      if (shortcut.type === "openProjectFilter") {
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

      if (shortcut.type === "prevProject" || shortcut.type === "nextProject") {
        e.preventDefault();
        e.stopPropagation();
        store.cycleVisibleProject(shortcut.type === "prevProject" ? -1 : 1);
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
        case "prevWorktree":
          e.preventDefault();
          e.stopPropagation();
          store.cycleProjectWorktree(-1);
          break;
        case "nextWorktree":
          e.preventDefault();
          e.stopPropagation();
          store.cycleProjectWorktree(1);
          break;
        case "toggleGitPanel":
          if (gitToggleRef.current.isGitRepo) {
            e.preventDefault();
            e.stopPropagation();
            gitToggleRef.current.toggle();
          }
          break;
        case "newTab":
          e.preventDefault();
          e.stopPropagation();
          setGitPanelOpen(false);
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
          setGitPanelOpen(false);
          store.cycleActiveWorkspaceTab(-1);
          break;
        case "nextTab":
          e.preventDefault();
          e.stopPropagation();
          setGitPanelOpen(false);
          store.cycleActiveWorkspaceTab(1);
          break;
        case "selectTab":
          e.preventDefault();
          e.stopPropagation();
          setGitPanelOpen(false);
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
        const mainWt = repoInfo?.worktrees.find(
          (w) => w.isMain || w.path === project.path,
        );
        return {
          projectId: project.id,
          name: project.name,
          emoji: project.emoji ?? null,
          branch: workspaceBranchLabel(mainWt, repoInfo?.currentBranch ?? null),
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
          branch: workspaceBranchLabel(wt, null),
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
  const isGitRepo = Boolean(activeWorkspaceMeta?.isGitRepo);

  // Close the Source Control panel automatically if navigation lands on a non-Git workspace.
  useEffect(() => {
    if (gitPanelOpen && !isGitRepo) {
      setGitPanelOpen(false);
    }
  }, [gitPanelOpen, isGitRepo]);

  const handleRefreshActiveRepo = useCallback(() => {
    if (activeProjectId) {
      void useAppStore.getState().refreshProjectGit(activeProjectId);
    }
  }, [activeProjectId]);

  const handleToggleGitPanel = useCallback(() => {
    if (!isGitRepo) return;
    setGitPanelOpen((open) => {
      const opening = !open;
      if (opening && activeProjectId) {
        void useAppStore.getState().refreshProjectGit(activeProjectId);
      }
      return opening;
    });
  }, [activeProjectId, isGitRepo]);

  gitToggleRef.current = {
    isGitRepo,
    toggle: handleToggleGitPanel,
  };

  const showGitPanel = gitPanelOpen && Boolean(activeWorkspacePath) && isGitRepo;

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
        Loading...
      </div>
    );
  }

  return (
    <div className="flex h-full w-full flex-col overflow-hidden bg-app text-fg">
      <TitleBar
        workspaceName={activeWorkspaceMeta?.name ?? null}
        workspaceEmoji={activeWorkspaceMeta?.emoji ?? null}
        branchName={activeWorkspaceMeta?.branch ?? null}
        isGitRepo={isGitRepo}
        sidebarCollapsed={sidebarCollapsed}
        gitPanelOpen={showGitPanel}
        onToggleGitPanel={handleToggleGitPanel}
        onAddProject={handleAddProject}
      />

      <div className="flex min-h-0 flex-1 overflow-hidden">
        <ActivityBar
          sidebarCollapsed={sidebarCollapsed}
          isGitRepo={isGitRepo}
          gitPanelOpen={showGitPanel}
          onToggleGitPanel={handleToggleGitPanel}
          onAddProject={handleAddProject}
          onOpenAgentHooksModal={handleOpenAgentHooksModal}
          onOpenShortcutsModal={handleOpenShortcutsModal}
          onOpenThemeModal={handleOpenThemeModal}
        />

        {!sidebarCollapsed && (
          <Sidebar
            onAddProject={handleAddProject}
            onOpenEmojiPicker={handleOpenEmojiPicker}
            onOpenCreateWorktree={handleOpenCreateWorktree}
            onOpenRemoveWorktree={handleOpenRemoveWorktree}
          />
        )}

        <main className="relative flex min-w-0 flex-1 flex-col bg-app">
          {!activeWorkspacePath ? (
            <EmptyState
              onAddProject={handleAddProject}
              onOpenThemeModal={handleOpenThemeModal}
              onOpenAgentHooksModal={handleOpenAgentHooksModal}
              onOpenShortcutsModal={handleOpenShortcutsModal}
            />
          ) : (
            <>
              <TabBar
                workspacePath={activeWorkspacePath}
                branchName={activeWorkspaceMeta?.branch ?? null}
                isGitRepo={isGitRepo}
                gitPanelOpen={showGitPanel}
                onToggleGitPanel={handleToggleGitPanel}
                onFocusTerminal={handleCloseGitPanel}
                tabs={activeWorkspaceTabs}
                activeTabId={activeTabId}
              />

              <div className="relative flex min-h-0 flex-1 overflow-hidden">
                {showGitPanel ? (
                  <GitPanel
                    workspacePath={activeWorkspacePath}
                    branchName={activeWorkspaceMeta?.branch ?? null}
                    onRefreshRepo={handleRefreshActiveRepo}
                    onClose={handleCloseGitPanel}
                  />
                ) : (
                  <div className="relative min-h-0 min-w-0 flex-1">
                    {activeTab ? (
                      <TerminalViewport tab={activeTab} />
                    ) : (
                      <div className="flex h-full w-full flex-col items-center justify-center gap-3 bg-terminal text-xs text-fg-muted">
                        <Terminal
                          className="h-8 w-8 text-fg-muted/50"
                          strokeWidth={1.4}
                        />
                        <p>No terminal tabs open in this workspace.</p>
                        <NewTerminalFallbackButton
                          workspacePath={activeWorkspacePath}
                        />
                      </div>
                    )}
                  </div>
                )}
              </div>
            </>
          )}

          <Toast />
        </main>
      </div>

      <StatusBar
        workspaceName={activeWorkspaceMeta?.name ?? null}
        branchName={activeWorkspaceMeta?.branch ?? null}
        isGitRepo={isGitRepo}
        tabCount={activeWorkspaceTabs.length}
        activeTab={activeTab}
        onToggleGitPanel={handleToggleGitPanel}
        onOpenAgentHooksModal={handleOpenAgentHooksModal}
        onOpenThemeModal={handleOpenThemeModal}
        onAddProject={handleAddProject}
      />

      {themeModalOpen && <ThemeModal onClose={handleCloseThemeModal} />}

      {agentHooksModalOpen && (
        <AgentHooksModal onClose={handleCloseAgentHooksModal} />
      )}

      {shortcutsModalOpen && (
        <ShortcutsModal onClose={handleCloseShortcutsModal} />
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
          repoInfo={repoInfoByProjectId[createWtProject.id] ?? null}
          onClose={handleCloseCreateModal}
          onCreate={async (branchName, baseRef) => {
            await useAppStore
              .getState()
              .createWorktree(createWtProject.id, branchName, baseRef);
          }}
          onSyncRepo={() => {
            void useAppStore.getState().refreshProjectGit(createWtProject.id);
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
