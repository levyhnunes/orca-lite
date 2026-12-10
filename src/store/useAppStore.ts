import { create } from "zustand";
import { extractFirstGrapheme } from "../lib/emoji";
import { baseName } from "../lib/paths";
import {
  canonicalizeDirectory,
  gitCreateWorktree,
  gitInspectRepo,
  gitRemoveWorktree,
  loadPersistedState,
  savePersistedState,
} from "../lib/tauri";
import { terminalSessions } from "../lib/terminalSessions";
import {
  applyDocumentTheme,
  cacheThemePrefs,
  DEFAULT_THEME_ID,
  INITIAL_THEME_PREFS,
  isThemeId,
  resolveTerminalTheme,
} from "../lib/themes";
import type {
  Project,
  RepoInfo,
  TerminalTab,
  ThemeId,
  WorktreeInfo,
} from "../types";

interface AppStore {
  initialized: boolean;
  theme: ThemeId;
  terminalDefaultTheme: boolean;
  /** Project ids selected in the sidebar filter; empty = show every project. */
  projectFilterIds: string[];
  projects: Project[];
  repoInfoByProjectId: Record<string, RepoInfo>;
  collapsedProjects: Record<string, boolean>;
  activeWorkspacePath: string | null;
  tabsByWorkspace: Record<string, TerminalTab[]>;
  activeTabByWorkspace: Record<string, string>;
  toast: string | null;

  hydrate: () => Promise<void>;
  setTheme: (theme: ThemeId) => void;
  setTerminalDefaultTheme: (useDefault: boolean) => void;
  toggleProjectFilter: (projectId: string) => void;
  clearProjectFilter: () => void;
  showToast: (message: string) => void;

  addProject: (folderPath: string) => Promise<void>;
  removeProject: (projectId: string) => Promise<void>;
  setProjectEmoji: (projectId: string, emoji: string | null) => void;
  toggleProjectCollapsed: (projectId: string) => void;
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
  createTab: (workspacePath: string) => void;
  closeTab: (workspacePath: string, tabId: string) => void;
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

function makeTab(workspacePath: string, existingCount: number): TerminalTab {
  return {
    id: `term_${crypto.randomUUID()}`,
    workspacePath,
    title: `Terminal ${existingCount + 1}`,
    status: "running",
    exitCode: null,
  };
}

function updateWorkspaceTab(
  tabsByWorkspace: Record<string, TerminalTab[]>,
  workspacePath: string,
  tabId: string,
  updater: (tab: TerminalTab) => TerminalTab,
): Record<string, TerminalTab[]> {
  const tabs = tabsByWorkspace[workspacePath];
  if (!tabs) return tabsByWorkspace;
  return {
    ...tabsByWorkspace,
    [workspacePath]: tabs.map((tab) => (tab.id === tabId ? updater(tab) : tab)),
  };
}

function omitKeys<T>(
  record: Record<string, T>,
  keys: Iterable<string>,
): Record<string, T> {
  const next = { ...record };
  for (const key of keys) {
    delete next[key];
  }
  return next;
}

function activateWorkspacePatch(
  state: Pick<AppStore, "tabsByWorkspace" | "activeTabByWorkspace">,
  workspacePath: string,
): Pick<
  AppStore,
  "activeWorkspacePath" | "tabsByWorkspace" | "activeTabByWorkspace"
> {
  const existingTabs = state.tabsByWorkspace[workspacePath] ?? [];
  if (existingTabs.length === 0) {
    const tab = makeTab(workspacePath, 0);
    return {
      activeWorkspacePath: workspacePath,
      tabsByWorkspace: { ...state.tabsByWorkspace, [workspacePath]: [tab] },
      activeTabByWorkspace: {
        ...state.activeTabByWorkspace,
        [workspacePath]: tab.id,
      },
    };
  }

  return {
    activeWorkspacePath: workspacePath,
    tabsByWorkspace: state.tabsByWorkspace,
    activeTabByWorkspace: state.activeTabByWorkspace[workspacePath]
      ? state.activeTabByWorkspace
      : {
          ...state.activeTabByWorkspace,
          [workspacePath]: existingTabs[0].id,
        },
  };
}

/** Adds a project to an active sidebar filter so selecting it never hides it. */
function revealInFilter(filterIds: string[], projectId: string): string[] {
  return filterIds.length === 0 || filterIds.includes(projectId)
    ? filterIds
    : [...filterIds, projectId];
}

function collectTabIds(
  tabsByWorkspace: Record<string, TerminalTab[]>,
  workspacePaths: Iterable<string>,
): string[] {
  const ids: string[] = [];
  for (const wsPath of workspacePaths) {
    for (const tab of tabsByWorkspace[wsPath] ?? []) {
      ids.push(tab.id);
    }
  }
  return ids;
}

let toastTimer: number | null = null;
let persistQueue: Promise<void> = Promise.resolve();
let hydrating = false;

export const useAppStore = create<AppStore>((set, get) => ({
  initialized: false,
  theme: INITIAL_THEME_PREFS.theme,
  terminalDefaultTheme: INITIAL_THEME_PREFS.terminalDefaultTheme,
  projectFilterIds: [],
  projects: [],
  repoInfoByProjectId: {},
  collapsedProjects: {},
  activeWorkspacePath: null,
  tabsByWorkspace: {},
  activeTabByWorkspace: {},
  toast: null,

  setTheme: (theme: ThemeId) => {
    set((state) => (state.theme === theme ? state : { theme }));
  },

  setTerminalDefaultTheme: (useDefault: boolean) => {
    set((state) =>
      state.terminalDefaultTheme === useDefault
        ? state
        : { terminalDefaultTheme: useDefault },
    );
  },

  toggleProjectFilter: (projectId: string) => {
    set((state) => ({
      projectFilterIds: state.projectFilterIds.includes(projectId)
        ? state.projectFilterIds.filter((id) => id !== projectId)
        : [...state.projectFilterIds, projectId],
    }));
  },

  clearProjectFilter: () => {
    set((state) =>
      state.projectFilterIds.length === 0 ? state : { projectFilterIds: [] },
    );
  },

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
    if (hydrating || get().initialized) return;
    hydrating = true;
    try {
      const saved = await loadPersistedState();

      const [canonicalProjects, canonicalLast] = await Promise.all([
        Promise.all(
          saved.projects.map(async (project) => {
            const canon = await canonicalizeDirectory(project.path);
            return canon ? { ...project, path: canon } : project;
          }),
        ),
        saved.lastWorkspacePath
          ? canonicalizeDirectory(saved.lastWorkspacePath)
          : Promise.resolve(null),
      ]);

      const resolvedTheme = isThemeId(saved.theme)
        ? saved.theme
        : DEFAULT_THEME_ID;
      const resolvedTerminalDefault = Boolean(saved.terminalDefaultTheme);

      const targetWorkspace =
        canonicalLast ?? canonicalProjects[0]?.path ?? null;

      set((state) => ({
        theme: resolvedTheme,
        terminalDefaultTheme: resolvedTerminalDefault,
        projectFilterIds: (saved.projectFilterIds ?? []).filter((id) =>
          canonicalProjects.some((p) => p.id === id),
        ),
        projects: canonicalProjects,
        initialized: true,
        ...(targetWorkspace
          ? activateWorkspacePatch(state, targetWorkspace)
          : { activeWorkspacePath: null }),
      }));

      if (canonicalProjects.length > 0) {
        const entries = await Promise.all(
          canonicalProjects.map(async (project) => {
            try {
              const info = await gitInspectRepo(project.path);
              return [project.id, info] as const;
            } catch (err) {
              console.error(`Failed to inspect repo ${project.path}:`, err);
              return null;
            }
          }),
        );

        const nextRepoInfo: Record<string, RepoInfo> = {};
        for (const entry of entries) {
          if (entry) nextRepoInfo[entry[0]] = entry[1];
        }
        if (Object.keys(nextRepoInfo).length > 0) {
          set((state) => ({
            repoInfoByProjectId: {
              ...state.repoInfoByProjectId,
              ...nextRepoInfo,
            },
          }));
        }
      }
    } catch (err) {
      console.error("Failed to hydrate state:", err);
      set({ initialized: true });
    } finally {
      hydrating = false;
    }
  },

  addProject: async (folderPath: string) => {
    const canonical =
      (await canonicalizeDirectory(folderPath)) ??
      folderPath.replace(/[\\/]+$/, "");

    const existing = get().projects.find((p) => p.path === canonical);
    if (existing) {
      set((state) => ({
        projectFilterIds: revealInFilter(state.projectFilterIds, existing.id),
      }));
      get().selectWorkspace(existing.path);
      get().showToast(`Projeto "${existing.name}" já está na lista.`);
      return;
    }

    const project: Project = {
      id: `proj_${crypto.randomUUID()}`,
      name: baseName(canonical),
      path: canonical,
    };

    set((state) => ({
      projects: [...state.projects, project],
      projectFilterIds: revealInFilter(state.projectFilterIds, project.id),
      ...activateWorkspacePatch(state, project.path),
    }));

    await get().refreshProjectGit(project.id);
  },

  removeProject: async (projectId: string) => {
    const state = get();
    const project = state.projects.find((p) => p.id === projectId);
    if (!project) return;

    const repoInfo = state.repoInfoByProjectId[projectId];
    const workspacePaths = new Set<string>([project.path]);
    for (const wt of repoInfo?.worktrees ?? []) {
      workspacePaths.add(wt.path);
    }

    await terminalSessions.destroyMany(
      collectTabIds(state.tabsByWorkspace, workspacePaths),
    );

    set((current) => {
      const nextProjects = current.projects.filter((p) => p.id !== projectId);
      const nextTabsByWorkspace = omitKeys(
        current.tabsByWorkspace,
        workspacePaths,
      );
      const nextActiveTabByWorkspace = omitKeys(
        current.activeTabByWorkspace,
        workspacePaths,
      );
      const nextRepoInfo = omitKeys(current.repoInfoByProjectId, [projectId]);
      const nextCollapsed = omitKeys(current.collapsedProjects, [projectId]);

      const nextFilterIds = current.projectFilterIds.includes(projectId)
        ? current.projectFilterIds.filter((id) => id !== projectId)
        : current.projectFilterIds;

      const shouldFallback =
        current.activeWorkspacePath !== null &&
        workspacePaths.has(current.activeWorkspacePath);
      // Fall back to a project the sidebar filter still shows.
      const fallbackProject =
        nextProjects.find((p) => nextFilterIds.includes(p.id)) ??
        nextProjects[0];
      const nextActive = shouldFallback
        ? (fallbackProject?.path ?? null)
        : current.activeWorkspacePath;

      const base = {
        projects: nextProjects,
        projectFilterIds: nextFilterIds,
        repoInfoByProjectId: nextRepoInfo,
        collapsedProjects: nextCollapsed,
        tabsByWorkspace: nextTabsByWorkspace,
        activeTabByWorkspace: nextActiveTabByWorkspace,
      };

      if (shouldFallback && nextActive) {
        return {
          ...base,
          ...activateWorkspacePatch(base, nextActive),
        };
      }

      return { ...base, activeWorkspacePath: nextActive };
    });
  },

  setProjectEmoji: (projectId: string, emoji: string | null) => {
    const normalized = emoji ? extractFirstGrapheme(emoji) : null;
    set((state) => {
      const current = state.projects.find((p) => p.id === projectId);
      if (!current) return state;
      if ((current.emoji ?? null) === normalized) return state;

      return {
        projects: state.projects.map((p) => {
          if (p.id !== projectId) return p;
          if (normalized) {
            return { ...p, emoji: normalized };
          }
          const next: Project = { ...p };
          delete next.emoji;
          return next;
        }),
      };
    });
  },

  toggleProjectCollapsed: (projectId: string) => {
    set((state) => ({
      collapsedProjects: {
        ...state.collapsedProjects,
        [projectId]: !state.collapsedProjects[projectId],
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

    const { worktree, worktrees } = await gitCreateWorktree({
      repoPath: project.path,
      branchName,
      baseRef,
    });

    set((state) => {
      const existingInfo = state.repoInfoByProjectId[projectId];
      const nextCollapsed = state.collapsedProjects[projectId]
        ? omitKeys(state.collapsedProjects, [projectId])
        : state.collapsedProjects;

      return {
        collapsedProjects: nextCollapsed,
        repoInfoByProjectId: existingInfo
          ? {
              ...state.repoInfoByProjectId,
              [projectId]: { ...existingInfo, worktrees },
            }
          : state.repoInfoByProjectId,
        ...activateWorkspacePatch(state, worktree.path),
      };
    });

    get().showToast(`Worktree "${worktree.branch ?? branchName}" criada.`);
    return worktree;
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

    // Destroy open sessions inside this worktree before git removes the directory.
    await terminalSessions.destroyMany(
      collectTabIds(state.tabsByWorkspace, [worktreePath]),
    );

    await gitRemoveWorktree({
      repoPath: project.path,
      worktreePath,
      force,
      deleteBranch,
      branchName,
    });

    set((current) => {
      const nextTabsByWorkspace = omitKeys(current.tabsByWorkspace, [
        worktreePath,
      ]);
      const nextActiveTabByWorkspace = omitKeys(current.activeTabByWorkspace, [
        worktreePath,
      ]);
      const existingInfo = current.repoInfoByProjectId[projectId];
      const nextRepoInfo = existingInfo
        ? {
            ...current.repoInfoByProjectId,
            [projectId]: {
              ...existingInfo,
              worktrees: existingInfo.worktrees.filter(
                (wt) => wt.path !== worktreePath,
              ),
            },
          }
        : current.repoInfoByProjectId;

      const base = {
        repoInfoByProjectId: nextRepoInfo,
        tabsByWorkspace: nextTabsByWorkspace,
        activeTabByWorkspace: nextActiveTabByWorkspace,
      };

      if (current.activeWorkspacePath === worktreePath) {
        return {
          ...base,
          ...activateWorkspacePatch(base, project.path),
        };
      }

      return base;
    });

    get().showToast("Worktree removida.");
  },

  selectWorkspace: (workspacePath: string) => {
    set((state) => {
      if (
        state.activeWorkspacePath === workspacePath &&
        (state.tabsByWorkspace[workspacePath]?.length ?? 0) > 0
      ) {
        return state;
      }
      return activateWorkspacePatch(state, workspacePath);
    });
  },

  createTab: (workspacePath: string) => {
    set((state) => {
      const existingTabs = state.tabsByWorkspace[workspacePath] ?? [];
      const tab = makeTab(workspacePath, existingTabs.length);
      return {
        tabsByWorkspace: {
          ...state.tabsByWorkspace,
          [workspacePath]: [...existingTabs, tab],
        },
        activeTabByWorkspace: {
          ...state.activeTabByWorkspace,
          [workspacePath]: tab.id,
        },
      };
    });
  },

  closeTab: (workspacePath: string, tabId: string) => {
    void terminalSessions.destroy(tabId);

    set((state) => {
      const currentTabs = state.tabsByWorkspace[workspacePath] ?? [];
      const idx = currentTabs.findIndex((t) => t.id === tabId);
      if (idx === -1) return state;

      const remaining = currentTabs.filter((t) => t.id !== tabId);
      const nextActiveTabByWorkspace = { ...state.activeTabByWorkspace };

      if (state.activeTabByWorkspace[workspacePath] === tabId) {
        if (remaining.length > 0) {
          nextActiveTabByWorkspace[workspacePath] =
            remaining[Math.min(idx, remaining.length - 1)].id;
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
    set((state) => {
      const current = state.tabsByWorkspace[workspacePath]?.find(
        (t) => t.id === tabId,
      );
      if (!current || current.title === trimmed) return state;
      return {
        tabsByWorkspace: updateWorkspaceTab(
          state.tabsByWorkspace,
          workspacePath,
          tabId,
          (t) => ({ ...t, title: trimmed }),
        ),
      };
    });
  },

  restartTab: (workspacePath: string, tabId: string) => {
    set((state) => ({
      tabsByWorkspace: updateWorkspaceTab(
        state.tabsByWorkspace,
        workspacePath,
        tabId,
        (t) => ({
          ...t,
          status: "running",
          exitCode: null,
        }),
      ),
    }));
    terminalSessions.restart(tabId);
  },

  markTabExited: (
    workspacePath: string,
    tabId: string,
    exitCode: number | null,
  ) => {
    set((state) => ({
      tabsByWorkspace: updateWorkspaceTab(
        state.tabsByWorkspace,
        workspacePath,
        tabId,
        (t) => ({ ...t, status: "exited", exitCode }),
      ),
    }));
  },

  setActiveTab: (workspacePath: string, tabId: string) => {
    set((state) => {
      if (state.activeTabByWorkspace[workspacePath] === tabId) return state;
      return {
        activeTabByWorkspace: {
          ...state.activeTabByWorkspace,
          [workspacePath]: tabId,
        },
      };
    });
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

terminalSessions.setExitHandler((workspacePath, tabId, exitCode) => {
  useAppStore.getState().markTabExited(workspacePath, tabId, exitCode);
});

// Apply initial cached theme once before first paint (without rewriting localStorage).
applyDocumentTheme(
  INITIAL_THEME_PREFS.theme,
  INITIAL_THEME_PREFS.terminalDefaultTheme,
);
terminalSessions.setTheme(
  resolveTerminalTheme(
    INITIAL_THEME_PREFS.theme,
    INITIAL_THEME_PREFS.terminalDefaultTheme,
  ),
);

// Single reactive theme pipeline syncing DOM, xterm, and boot cache.
useAppStore.subscribe((state, prev) => {
  if (
    state.theme === prev.theme &&
    state.terminalDefaultTheme === prev.terminalDefaultTheme
  ) {
    return;
  }

  applyDocumentTheme(state.theme, state.terminalDefaultTheme);
  terminalSessions.setTheme(
    resolveTerminalTheme(state.theme, state.terminalDefaultTheme),
  );
  cacheThemePrefs(state.theme, state.terminalDefaultTheme);
});

// Single serialized persistence pipeline reacting to persisted-state changes
// only after initial hydration completes.
useAppStore.subscribe((state, prev) => {
  if (!state.initialized || !prev.initialized) return;
  if (
    state.projects === prev.projects &&
    state.activeWorkspacePath === prev.activeWorkspacePath &&
    state.theme === prev.theme &&
    state.terminalDefaultTheme === prev.terminalDefaultTheme &&
    state.projectFilterIds === prev.projectFilterIds
  ) {
    return;
  }

  const snapshot = {
    projects: state.projects,
    lastWorkspacePath: state.activeWorkspacePath,
    theme: state.theme,
    terminalDefaultTheme: state.terminalDefaultTheme,
    projectFilterIds: state.projectFilterIds,
  };
  persistQueue = persistQueue
    .then(() => savePersistedState(snapshot))
    .catch((err) => {
      console.error("Failed to save state:", err);
    });
});
