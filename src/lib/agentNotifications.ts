import { baseName } from "./paths";
import { sendDesktopNotification } from "./tauri";
import type { Project, RepoInfo, TabAgentState, TerminalTab } from "../types";

const NOTIFICATION_COOLDOWN_MS = 2500;

export interface AgentNotificationContext {
  enabled: boolean;
  tabId: string;
  workspacePath: string;
  prevState: TabAgentState | undefined;
  nextState: TabAgentState | null;
  activeWorkspacePath: string | null;
  activeTabId: string | undefined;
  projects: Project[];
  repoInfoByProjectId: Record<string, RepoInfo>;
  tabs: TerminalTab[] | undefined;
}

const lastNotifiedAtByKey = new Map<string, number>();

function isTabVisibleAndFocused(
  workspacePath: string,
  tabId: string,
  activeWorkspacePath: string | null,
  activeTabId: string | undefined,
): boolean {
  if (typeof document === "undefined") return false;
  return (
    document.visibilityState === "visible" &&
    document.hasFocus() &&
    activeWorkspacePath === workspacePath &&
    activeTabId === tabId
  );
}

function resolveWorkspaceLabel(
  workspacePath: string,
  projects: Project[],
  repoInfoByProjectId: Record<string, RepoInfo>,
): string {
  for (const project of projects) {
    if (project.path === workspacePath) {
      return project.name;
    }
    const worktrees = repoInfoByProjectId[project.id]?.worktrees;
    if (!worktrees) continue;
    for (const wt of worktrees) {
      if (wt.path === workspacePath) {
        return wt.branch ? `${project.name} (${wt.branch})` : project.name;
      }
    }
  }
  return baseName(workspacePath);
}

function formatNotificationTitle(state: TabAgentState): string {
  const agent = state.agentName ?? "Agent";
  if (state.status === "waiting") {
    switch (state.reason) {
      case "permission":
        return `${agent} needs permission`;
      case "question":
        return `${agent} has a question`;
      case "error":
        return `${agent} hit an error`;
      default:
        return `${agent} is waiting for input`;
    }
  }
  return `${agent} finished`;
}

function formatNotificationBody(
  workspaceLabel: string,
  tabTitle: string | undefined,
  message: string | undefined,
): string {
  const location = tabTitle ? `${workspaceLabel} · ${tabTitle}` : workspaceLabel;
  return message ? `${location}\n${message}` : location;
}

function isCoolingDown(tabId: string, status: "waiting" | "done", now: number): boolean {
  const key = `${tabId}:${status}`;
  const prev = lastNotifiedAtByKey.get(key);
  if (prev !== undefined && now - prev < NOTIFICATION_COOLDOWN_MS) {
    return true;
  }
  // Opportunistically prune expired entries so closed tabs never accumulate.
  if (lastNotifiedAtByKey.size > 32) {
    for (const [entryKey, ts] of lastNotifiedAtByKey) {
      if (now - ts >= NOTIFICATION_COOLDOWN_MS) {
        lastNotifiedAtByKey.delete(entryKey);
      }
    }
  }
  lastNotifiedAtByKey.set(key, now);
  return false;
}

export function clearTabNotificationCooldown(tabId: string): void {
  lastNotifiedAtByKey.delete(`${tabId}:waiting`);
  lastNotifiedAtByKey.delete(`${tabId}:done`);
}

/**
 * Triggers a native desktop notification when an agent transitions into
 * `waiting` or `done` in an unfocused window or a background workspace/tab.
 */
export function maybeNotifyAgentTransition(ctx: AgentNotificationContext): void {
  if (!ctx.enabled || !ctx.nextState) return;
  const { status } = ctx.nextState;
  if (status !== "waiting" && status !== "done") return;
  if (ctx.prevState?.status === status) return;

  if (
    isTabVisibleAndFocused(
      ctx.workspacePath,
      ctx.tabId,
      ctx.activeWorkspacePath,
      ctx.activeTabId,
    )
  ) {
    return;
  }

  if (isCoolingDown(ctx.tabId, status, Date.now())) {
    return;
  }

  const workspaceLabel = resolveWorkspaceLabel(
    ctx.workspacePath,
    ctx.projects,
    ctx.repoInfoByProjectId,
  );
  const tabTitle = ctx.tabs?.find((t) => t.id === ctx.tabId)?.title;
  const title = formatNotificationTitle(ctx.nextState);
  const body = formatNotificationBody(
    workspaceLabel,
    tabTitle,
    ctx.nextState.message,
  );

  void sendDesktopNotification(title, body);
}
