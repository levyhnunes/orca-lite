import { useCallback, useEffect, useMemo, useState } from "react";
import { Plus, Terminal } from "lucide-react";
import { CreateWorktreeModal } from "./components/CreateWorktreeModal";
import { EmptyState } from "./components/EmptyState";
import { RemoveWorktreeModal } from "./components/RemoveWorktreeModal";
import { Sidebar } from "./components/Sidebar";
import { TabBar } from "./components/TabBar";
import { TerminalPane } from "./components/TerminalPane";
import { pickFolder } from "./lib/tauri";
import { useAppStore } from "./store/useAppStore";
import type { Project, WorktreeInfo } from "./types";

export function App() {
  const initialized = useAppStore((s) => s.initialized);
  const projects = useAppStore((s) => s.projects);
  const repoInfoByProjectId = useAppStore((s) => s.repoInfoByProjectId);
  const expandedProjects = useAppStore((s) => s.expandedProjects);
  const activeWorkspacePath = useAppStore((s) => s.activeWorkspacePath);
  const tabsByWorkspace = useAppStore((s) => s.tabsByWorkspace);
  const activeTabByWorkspace = useAppStore((s) => s.activeTabByWorkspace);
  const toast = useAppStore((s) => s.toast);

  const hydrate = useAppStore((s) => s.hydrate);
  const addProject = useAppStore((s) => s.addProject);
  const removeProject = useAppStore((s) => s.removeProject);
  const toggleProjectExpanded = useAppStore((s) => s.toggleProjectExpanded);
  const refreshProjectGit = useAppStore((s) => s.refreshProjectGit);
  const createWorktree = useAppStore((s) => s.createWorktree);
  const removeWorktree = useAppStore((s) => s.removeWorktree);
  const selectWorkspace = useAppStore((s) => s.selectWorkspace);
  const createTab = useAppStore((s) => s.createTab);
  const closeTab = useAppStore((s) => s.closeTab);
  const renameTab = useAppStore((s) => s.renameTab);
  const restartTab = useAppStore((s) => s.restartTab);
  const markTabExited = useAppStore((s) => s.markTabExited);
  const setActiveTab = useAppStore((s) => s.setActiveTab);
  const cycleActiveWorkspaceTab = useAppStore((s) => s.cycleActiveWorkspaceTab);
  const selectActiveWorkspaceTabByIndex = useAppStore(
    (s) => s.selectActiveWorkspaceTabByIndex,
  );

  const [createWtProject, setCreateWtProject] = useState<Project | null>(null);
  const [removeWtTarget, setRemoveWtTarget] = useState<{
    project: Project;
    worktree: WorktreeInfo;
  } | null>(null);

  useEffect(() => {
    hydrate();
  }, [hydrate]);

  const handleAddProject = useCallback(async () => {
    const folder = await pickFolder();
    if (folder) {
      await addProject(folder);
    }
  }, [addProject]);

  // Global keyboard shortcuts (macOS Cmd / Ctrl).
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (!e.metaKey) return;
      // Ignore shortcuts while typing in inputs/modals.
      const target = e.target as HTMLElement | null;
      const inInput =
        target &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.tagName === "SELECT") &&
        !target.classList.contains("xterm-helper-textarea");
      if (inInput) return;

      const key = e.key.toLowerCase();

      if (key === "o") {
        e.preventDefault();
        handleAddProject();
        return;
      }

      if (!activeWorkspacePath) return;

      if (key === "t") {
        e.preventDefault();
        createTab(activeWorkspacePath);
      } else if (key === "w") {
        const activeTabId = activeTabByWorkspace[activeWorkspacePath];
        if (activeTabId) {
          e.preventDefault();
          closeTab(activeWorkspacePath, activeTabId);
        }
      } else if (e.shiftKey && key === "[") {
        e.preventDefault();
        cycleActiveWorkspaceTab(-1);
      } else if (e.shiftKey && key === "]") {
        e.preventDefault();
        cycleActiveWorkspaceTab(1);
      } else if (key >= "1" && key <= "9") {
        e.preventDefault();
        selectActiveWorkspaceTabByIndex(Number(key) - 1);
      }
    };

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    activeWorkspacePath,
    activeTabByWorkspace,
    closeTab,
    createTab,
    cycleActiveWorkspaceTab,
    handleAddProject,
    selectActiveWorkspaceTabByIndex,
  ]);

  // Resolve metadata (name + branch) for the currently selected workspace.
  const activeWorkspaceMeta = useMemo(() => {
    if (!activeWorkspacePath) return null;

    for (const project of projects) {
      const repoInfo = repoInfoByProjectId[project.id];
      if (project.path === activeWorkspacePath) {
        return {
          name: project.name,
          branch: repoInfo?.currentBranch ?? null,
        };
      }
      const wt = repoInfo?.worktrees.find((w) => w.path === activeWorkspacePath);
      if (wt) {
        return {
          name: project.name,
          branch: wt.branch ?? (wt.isDetached ? wt.head : null),
        };
      }
    }

    const parts = activeWorkspacePath.split(/[\\/]/);
    return {
      name: parts[parts.length - 1] || activeWorkspacePath,
      branch: null,
    };
  }, [activeWorkspacePath, projects, repoInfoByProjectId]);

  const activeWorkspaceTabs = activeWorkspacePath
    ? (tabsByWorkspace[activeWorkspacePath] ?? [])
    : [];
  const activeTabId = activeWorkspacePath
    ? (activeTabByWorkspace[activeWorkspacePath] ?? null)
    : null;

  // Flatten all open tabs across all workspaces so background shells stay alive.
  const allTabs = useMemo(
    () => Object.values(tabsByWorkspace).flat(),
    [tabsByWorkspace],
  );

  if (!initialized) {
    return (
      <div className="flex h-full w-full items-center justify-center bg-[#0d1015] text-xs text-zinc-500">
        Carregando...
      </div>
    );
  }

  return (
    <div className="flex h-full w-full overflow-hidden bg-[#0d1015] text-zinc-100">
      <Sidebar
        projects={projects}
        repoInfoByProjectId={repoInfoByProjectId}
        expandedProjects={expandedProjects}
        activeWorkspacePath={activeWorkspacePath}
        tabsByWorkspace={tabsByWorkspace}
        onAddProject={handleAddProject}
        onRemoveProject={(project) => removeProject(project.id)}
        onToggleExpand={toggleProjectExpanded}
        onRefreshGit={refreshProjectGit}
        onSelectWorkspace={selectWorkspace}
        onOpenCreateWorktree={(project) => setCreateWtProject(project)}
        onOpenRemoveWorktree={(project, worktree) =>
          setRemoveWtTarget({ project, worktree })
        }
      />

      <main className="relative flex min-w-0 flex-1 flex-col bg-[#0d1015]">
        {!activeWorkspacePath ? (
          <EmptyState onAddProject={handleAddProject} />
        ) : (
          <>
            <TabBar
              workspaceName={activeWorkspaceMeta?.name ?? ""}
              workspacePath={activeWorkspacePath}
              branchName={activeWorkspaceMeta?.branch ?? null}
              tabs={activeWorkspaceTabs}
              activeTabId={activeTabId}
              onSelectTab={(tabId) => setActiveTab(activeWorkspacePath, tabId)}
              onCreateTab={() => createTab(activeWorkspacePath)}
              onCloseTab={(tabId) => closeTab(activeWorkspacePath, tabId)}
              onRenameTab={(tabId, title) =>
                renameTab(activeWorkspacePath, tabId, title)
              }
            />

            <div className="relative min-h-0 flex-1">
              {activeWorkspaceTabs.length === 0 && (
                <div className="flex h-full w-full flex-col items-center justify-center gap-3 text-xs text-zinc-500">
                  <Terminal className="h-7 w-7 text-zinc-600" />
                  <p>Nenhuma aba de terminal aberta neste workspace.</p>
                  <button
                    type="button"
                    onClick={() => createTab(activeWorkspacePath)}
                    className="inline-flex items-center gap-1.5 rounded-lg bg-sky-500/15 px-3 py-1.5 font-medium text-sky-300 transition hover:bg-sky-500/25"
                  >
                    <Plus className="h-3.5 w-3.5" />
                    Abrir terminal (⌘T)
                  </button>
                </div>
              )}

              {allTabs.map((tab) => {
                const isActive =
                  tab.workspacePath === activeWorkspacePath &&
                  tab.id === activeTabId;
                return (
                  <TerminalPane
                    key={tab.id}
                    tab={tab}
                    isActive={isActive}
                    onExit={(code) =>
                      markTabExited(tab.workspacePath, tab.id, code)
                    }
                    onRestart={() => restartTab(tab.workspacePath, tab.id)}
                  />
                );
              })}
            </div>
          </>
        )}

        {toast && (
          <div className="pointer-events-none absolute bottom-4 right-4 z-40 rounded-lg border border-zinc-700/80 bg-[#151a24]/95 px-3.5 py-2 text-xs text-zinc-200 shadow-xl">
            {toast}
          </div>
        )}
      </main>

      {createWtProject && (
        <CreateWorktreeModal
          project={createWtProject}
          onClose={() => setCreateWtProject(null)}
          onCreate={async (branchName, baseRef) => {
            await createWorktree(createWtProject.id, branchName, baseRef);
          }}
        />
      )}

      {removeWtTarget && (
        <RemoveWorktreeModal
          project={removeWtTarget.project}
          worktree={removeWtTarget.worktree}
          onClose={() => setRemoveWtTarget(null)}
          onConfirm={async (force, deleteBranch) => {
            await removeWorktree({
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
