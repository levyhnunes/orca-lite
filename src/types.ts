export type ThemeId = "midnight" | "obsidian" | "nordic" | "paper";

export interface Project {
  id: string;
  name: string;
  path: string;
  emoji?: string;
}

export interface PersistedState {
  projects: Project[];
  lastWorkspacePath: string | null;
  theme?: ThemeId;
  terminalDefaultTheme?: boolean;
  /** Project ids selected in the sidebar filter; empty = show every project. */
  projectFilterIds?: string[];
  /** Terminal font size in px chosen via Cmd +/-; absent = default size. */
  terminalFontSize?: number;
}

export interface WorktreeInfo {
  path: string;
  head: string;
  branch: string | null;
  isMain: boolean;
  isDetached: boolean;
}

export interface RepoInfo {
  isGitRepo: boolean;
  currentBranch: string | null;
  worktreesDir: string | null;
  worktrees: WorktreeInfo[];
}

export interface CreateWorktreeResult {
  worktree: WorktreeInfo;
  worktrees: WorktreeInfo[];
}

export interface TerminalTab {
  id: string;
  workspacePath: string;
  title: string;
  status: "running" | "exited";
  exitCode: number | null;
}

export type AgentStatus = "idle" | "working" | "waiting" | "done";

export type AgentStatusReason = "permission" | "question" | "error";

export type AgentSignalSource = "hook" | "terminal";

export interface TabAgentState {
  status: AgentStatus;
  source: AgentSignalSource;
  reason?: AgentStatusReason;
  agentName?: string;
  message?: string;
  updatedAt: number;
}

export interface WorkspaceAgentSummary {
  status: AgentStatus;
  count: number;
  reason?: AgentStatusReason;
  agentName?: string;
  message?: string;
}

export interface AgentHookEvent {
  tabId: string;
  ptyId?: string;
  status: AgentStatus;
  reason?: AgentStatusReason;
  agentName?: string;
  message?: string;
}

export interface AgentIntegrationInfo {
  id: string;
  name: string;
  configPath: string;
  installed: boolean;
  detected: boolean;
}

export type PtyEvent =
  | { kind: "data"; data: Uint8Array }
  | { kind: "exit"; exitCode: number | null };
