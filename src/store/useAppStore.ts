import { create } from "zustand";
import {
  gitCreateWorktree,
  gitInspectRepo,
  gitRemoveWorktree,
  loadPersistedState,
  ptyKill,
  savePersistedState,
  validateDirectory,
} from "../lib/tauri";
import type { Project, RepoInfo, TerminalTab, WorktreeInfo } from "../types";

interface AppStore {
  initialized: boolean;
  projects: Project[];
  repoInfoByProjectId: Record<string, RepoInfo>;
  expandedProjects: Record<string, boolean>;
  activeWorkspacePath: string | null;
  tabsByWorkspace: Record<string, TerminalTab[]>;
  activeTabByWorkspace: Record<string, string>;
  toast: string | null;

  hydrate: () => Promise<void>;
  clearToast: () => void;
  showToast: (message: string) => void;

  addProject: (folderPath: string) => Promise<void>;
  removeProject: (projectId: string) => Promise<void>;
  toggleProjectExpanded: (projectId: string) => void;
  refreshProjectGit: (projectId: string) => Promise<void>;

  createWorktree: (
    projectId: string,
    branchName: string,
    baseRef?: string,
  ) => Promise<WorktreeInfo>;
  removeWorktree: (params: {
    projectId: string;
    worktreePath: string;
    force: boolean;
    deleteBranch: boolean;
    branchName?: string | null;
  }) => Promise<void>;

  selectWorkspace: (workspacePath: string) => void;
  createTab: (workspacePath: string, title?: string) => TerminalTab;
  closeTab: (workspacePath: string, tabId: string) => Promise<void>;
  renameTab: (workspacePath: string, tabId: string, title: string) => void;
  restartTab: (workspacePath: string, tabId: string) => void;
  markTabExited: (
    workspacePath: string,
    tabId: string,
    exitCode: number | null,
  ) => void;
  setActiveTab: (workspacePath: string, tabId: string) => void;
  cycleActiveWorkspaceTab: (delta: number) => void;
  selectActiveWorkspaceTabByIndex: (index: number) => void;
}

function makeId(prefix: string): string {
  if (typeof crypto !== "undefined" && "randomUUID" in crypto) {
    return `${prefix}_${crypto.randomUUID()}`;
  }
  return `${prefix}_${Date.now()}_${Math.random().toString(36).slice(2, 9)}`;
}

function baseName(folderPath: string): string {
  const cleaned = folderPath.replace(/[\\/]+$/, "");
  const parts = cleaned.split(/[\\/]/);
  return parts[parts.length - 1] || folderPath;
}

function persist(projects: Project[], lastWorkspacePath: string | null) {
  savePersistedState({ projects, lastWorkspacePath }).catch((err) => {
    console.error("Failed to save state:", err);
  });
}

let toastTimer: number | null = null;

export const useAppStore = create<AppStore>((set, get) => ({
  initialized: false,
  projects: [],
  repoInfoByProjectId: {},
  expandedProjects: {},
  activeWorkspacePath: null,
  tabsByWorkspace: {},
  activeTabByWorkspace: {},
  toast: null,

  clearToast: () => set({ toast: null }),

  showToast: (message: string) => {
    if (toastTimer) {
      window.clearTimeout(toastTimer);
    }
    set({ toast: message });
    toastTimer = window.setTimeout(() => {
      set({ toast: null });
      toastTimer = null;
    }, 3500);
  },

  hydrate: async () => {
    try {
      const saved = await loadPersistedState();
      const expanded: Record<string, boolean> = {};
      for (const project of saved.projects) {
        expanded[project.id] = true;
      }

      set({
        projects: saved.projects,
        expandedProjects: expanded,
        initialized: true,
      });

      // Inspect git info for all saved projects in parallel.
      await Promise.all(
        saved.projects.map(async (project) => {
          try {
            const info = await gitInspectRepo(project.path);
            set((state) => ({
              repoInfoByProjectId: {
                ...state.repoInfoByProjectId,
                [project.id]: info,
              },
            }));
          } catch (err) {
            console.error(`Failed to inspect repo ${project.path}:`, err);
          }
        }),
      );

      // Restore last active workspace if valid, or fall back to first project.
      let targetWorkspace = saved.lastWorkspacePath;
      if (targetWorkspace) {
        const valid = await validateDirectory(targetWorkspace).catch(() => false);
        if (!valid) {
          targetWorkspace = null;
        }
      }
      if (!targetWorkspace && saved.projects.length > 0) {
        targetWorkspace = saved.projects[0].path;
      }

      if (targetWorkspace) {
        get().selectWorkspace(targetWorkspace);
      }
    } catch (err) {
      console.error("Failed to hydrate state:", err);
      set({ initialized: true });
    }
  },

  addProject: async (folderPath: string) => {
    const normalized = folderPath.replace(/[\\/]+$/, "");
    const existing = get().projects.find((p) => p.path === normalized);
    if (existing) {
      get().selectWorkspace(existing.path);
      get().showToast(`Projeto "${existing.name}" já está na lista.`);
      return;
    }

    const project: Project = {
      id: makeId("proj"),
      name: baseName(normalized),
      path: normalized,
      addedAt: Date.now(),
    };

    const nextProjects = [...get().projects, project];
    set((state) => ({
      projects: nextProjects,
      expandedProjects: { ...state.expandedProjects, [project.id]: true },
    }));

    persist(nextProjects, project.path);
    get().selectWorkspace(project.path);
    await get().refreshProjectGit(project.id);
  },

  removeProject: async (projectId: string) => {
    const state = get();
    const project = state.projects.find((p) => p.id === projectId);
    if (!project) return;

    const repoInfo = state.repoInfoByProjectId[projectId];
    const workspacePaths = new Set<string>([project.path]);
    if (repoInfo?.worktrees) {
      for (const wt of repoInfo.worktrees) {
        workspacePaths.add(wt.path);
      }
    }

    // Kill all PTYs tied to this project and its worktrees.
    const killPromises: Promise<void>[] = [];
    for (const wsPath of workspacePaths) {
      const tabs = state.tabsByWorkspace[wsPath] ?? [];
      for (const tab of tabs) {
        killPromises.push(ptyKill(tab.id).catch(() => {}));
      }
    }
    await Promise.all(killPromises);

    const nextProjects = state.projects.filter((p) => p.id !== projectId);
    const nextTabsByWorkspace = { ...state.tabsByWorkspace };
    const nextActiveTabByWorkspace = { ...state.activeTabByWorkspace };
    for (const wsPath of workspacePaths) {
      delete nextTabsByWorkspace[wsPath];
      delete nextActiveTabByWorkspace[wsPath];
    }

    const nextRepoInfo = { ...state.repoInfoByProjectId };
    delete nextRepoInfo[projectId];

    let nextActiveWorkspace = state.activeWorkspacePath;
    if (nextActiveWorkspace && workspacePaths.has(nextActiveWorkspace)) {
      nextActiveWorkspace = nextProjects[0]?.path ?? null;
    }

    set({
      projects: nextProjects,
      repoInfoByProjectId: nextRepoInfo,
      tabsByWorkspace: nextTabsByWorkspace,
      activeTabByWorkspace: nextActiveTabByWorkspace,
      activeWorkspacePath: nextActiveWorkspace,
    });

    persist(nextProjects, nextActiveWorkspace);

    if (nextActiveWorkspace) {
      get().selectWorkspace(nextActiveWorkspace);
    }
  },

  toggleProjectExpanded: (projectId: string) => {
    set((state) => ({
      expandedProjects: {
        ...state.expandedProjects,
        [projectId]: !(state.expandedProjects[projectId] ?? true),
      },
    }));
  },

  refreshProjectGit: async (projectId: string) => {
    const project = get().projects.find((p) => p.id === projectId);
    if (!project) return;
    try {
      const info = await gitInspectRepo(project.path);
      set((state) => ({
        repoInfoByProjectId: {
          ...state.repoInfoByProjectId,
          [projectId]: info,
        },
      }));
    } catch (err) {
      console.error("Failed to refresh git info:", err);
    }
  },

  createWorktree: async (projectId, branchName, baseRef) => {
    const project = get().projects.find((p) => p.id === projectId);
    if (!project) {
      throw new Error("Projeto não encontrado.");
    }

    const created = await gitCreateWorktree({
      repoPath: project.path,
      branchName,
      baseRef,
    });

    await get().refreshProjectGit(projectId);
    set((state) => ({
      expandedProjects: { ...state.expandedProjects, [projectId]: true },
    }));
    get().selectWorkspace(created.path);
    get().showToast(`Worktree "${created.branch ?? branchName}" criada.`);
    return created;
  },

  removeWorktree: async ({
    projectId,
    worktreePath,
    force,
    deleteBranch,
    branchName,
  }) => {
    const state = get();
    const project = state.projects.find((p) => p.id === projectId);
    if (!project) return;

    // Kill open terminals inside this worktree first so handles aren't locked.
    const tabs = state.tabsByWorkspace[worktreePath] ?? [];
    await Promise.all(tabs.map((t) => ptyKill(t.id).catch(() => {})));

    await gitRemoveWorktree({
      repoPath: project.path,
      worktreePath,
      force,
      deleteBranch,
      branchName,
    });

    const nextTabsByWorkspace = { ...get().tabsByWorkspace };
    const nextActiveTabByWorkspace = { ...get().activeTabByWorkspace };
    delete nextTabsByWorkspace[worktreePath];
    delete nextActiveTabByWorkspace[worktreePath];

    const fallbackWorkspace =
      get().activeWorkspacePath === worktreePath
        ? project.path
        : get().activeWorkspacePath;

    set({
      tabsByWorkspace: nextTabsByWorkspace,
      activeTabByWorkspace: nextActiveTabByWorkspace,
      activeWorkspacePath: fallbackWorkspace,
    });

    await get().refreshProjectGit(projectId);
    if (fallbackWorkspace) {
      get().selectWorkspace(fallbackWorkspace);
    }
    get().showToast("Worktree removida.");
  },

  selectWorkspace: (workspacePath: string) => {
    const state = get();
    const existingTabs = state.tabsByWorkspace[workspacePath] ?? [];

    set({ activeWorkspacePath: workspacePath });
    persist(state.projects, workspacePath);

    if (existingTabs.length === 0) {
      get().createTab(workspacePath);
    } else if (!state.activeTabByWorkspace[workspacePath]) {
      set((s) => ({
        activeTabByWorkspace: {
          ...s.activeTabByWorkspace,
          [workspacePath]: existingTabs[0].id,
        },
      }));
    }
  },

  createTab: (workspacePath: string, title?: string) => {
    const existingTabs = get().tabsByWorkspace[workspacePath] ?? [];
    const nextIndex = existingTabs.length + 1;
    const tab: TerminalTab = {
      id: makeId("term"),
      workspacePath,
      title: title?.trim() || `Terminal ${nextIndex}`,
      status: "running",
      exitCode: null,
      restartNonce: 0,
    };

    set((state) => ({
      tabsByWorkspace: {
        ...state.tabsByWorkspace,
        [workspacePath]: [...(state.tabsByWorkspace[workspacePath] ?? []), tab],
      },
      activeTabByWorkspace: {
        ...state.activeTabByWorkspace,
        [workspacePath]: tab.id,
      },
    }));

    return tab;
  },

  closeTab: async (workspacePath: string, tabId: string) => {
    await ptyKill(tabId).catch(() => {});

    set((state) => {
      const currentTabs = state.tabsByWorkspace[workspacePath] ?? [];
      const idx = currentTabs.findIndex((t) => t.id === tabId);
      if (idx === -1) return state;

      const remaining = currentTabs.filter((t) => t.id !== tabId);
      const nextActiveTabByWorkspace = { ...state.activeTabByWorkspace };

      if (state.activeTabByWorkspace[workspacePath] === tabId) {
        if (remaining.length > 0) {
          const fallback = remaining[Math.min(idx, remaining.length - 1)];
          nextActiveTabByWorkspace[workspacePath] = fallback.id;
        } else {
          delete nextActiveTabByWorkspace[workspacePath];
        }
      }

      return {
        tabsByWorkspace: {
          ...state.tabsByWorkspace,
          [workspacePath]: remaining,
        },
        activeTabByWorkspace: nextActiveTabByWorkspace,
      };
    });
  },

  renameTab: (workspacePath: string, tabId: string, title: string) => {
    const trimmed = title.trim();
    if (!trimmed) return;
    set((state) => ({
      tabsByWorkspace: {
        ...state.tabsByWorkspace,
        [workspacePath]: (state.tabsByWorkspace[workspacePath] ?? []).map((t) =>
          t.id === tabId ? { ...t, title: trimmed } : t,
        ),
      },
    }));
  },

  restartTab: (workspacePath: string, tabId: string) => {
    set((state) => ({
      tabsByWorkspace: {
        ...state.tabsByWorkspace,
        [workspacePath]: (state.tabsByWorkspace[workspacePath] ?? []).map((t) =>
          t.id === tabId
            ? {
                ...t,
                status: "running",
                exitCode: null,
                restartNonce: t.restartNonce + 1,
              }
            : t,
        ),
      },
    }));
  },

  markTabExited: (workspacePath: string, tabId: string, exitCode: number | null) => {
    set((state) => ({
      tabsByWorkspace: {
        ...state.tabsByWorkspace,
        [workspacePath]: (state.tabsByWorkspace[workspacePath] ?? []).map((t) =>
          t.id === tabId ? { ...t, status: "exited", exitCode } : t,
        ),
      },
    }));
  },

  setActiveTab: (workspacePath: string, tabId: string) => {
    set((state) => ({
      activeTabByWorkspace: {
        ...state.activeTabByWorkspace,
        [workspacePath]: tabId,
      },
    }));
  },

  cycleActiveWorkspaceTab: (delta: number) => {
    const { activeWorkspacePath, tabsByWorkspace, activeTabByWorkspace } = get();
    if (!activeWorkspacePath) return;
    const tabs = tabsByWorkspace[activeWorkspacePath] ?? [];
    if (tabs.length < 2) return;
    const currentId = activeTabByWorkspace[activeWorkspacePath];
    const currentIdx = Math.max(
      0,
      tabs.findIndex((t) => t.id === currentId),
    );
    const nextIdx = (currentIdx + delta + tabs.length) % tabs.length;
    get().setActiveTab(activeWorkspacePath, tabs[nextIdx].id);
  },

  selectActiveWorkspaceTabByIndex: (index: number) => {
    const { activeWorkspacePath, tabsByWorkspace } = get();
    if (!activeWorkspacePath) return;
    const tabs = tabsByWorkspace[activeWorkspacePath] ?? [];
    if (index >= 0 && index < tabs.length) {
      get().setActiveTab(activeWorkspacePath, tabs[index].id);
    }
  },
}));
