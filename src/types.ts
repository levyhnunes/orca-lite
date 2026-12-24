export type ThemeId =
  | "vscode-dark"
  | "vscode-light"
  | "graphite"
  | "midnight"
  | "obsidian"
  | "nordic"
  | "paper";

export type SidebarDensity = "compact" | "comfortable";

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
  /** Sidebar width in px chosen by dragging its edge; absent = default width. */
  sidebarWidth?: number;
  /** Whether the left sidebar is collapsed (toggled via Cmd+B). */
  sidebarCollapsed?: boolean;
  /** Explorer sidebar row density; absent = "compact". */
  sidebarDensity?: SidebarDensity;
  /** Whether OS notifications for agent transitions are enabled; absent = true. */
  agentNotifications?: boolean;
  /** Custom global shortcut overrides (string = chord, null = disabled). */
  keybindings?: Record<string, string | null>;
  /** Whether clicking shortcut-backed UI controls shows a temporary Status Bar hint; absent = true. */
  shortcutHints?: boolean;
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

export interface WatchedProjectInput {
  projectId: string;
  path: string;
}

export interface GitRepoUpdatedEvent {
  projectId: string;
  repoInfo: RepoInfo;
}

export interface GitBranchInfo {
  name: string;
  shortName: string;
  isRemote: boolean;
  isCurrent: boolean;
  remote: string | null;
}

export interface GitSyncResult {
  message: string;
  branches: GitBranchInfo[];
}

export interface CreateWorktreeResult {
  worktree: WorktreeInfo;
  worktrees: WorktreeInfo[];
}

export type GitFileStatus =
  | "added"
  | "modified"
  | "deleted"
  | "renamed"
  | "copied"
  | "untracked"
  | "conflicted";

export interface GitFileChange {
  path: string;
  oldPath: string | null;
  status: GitFileStatus;
  staged: boolean;
  unstaged: boolean;
}

export interface GitCommitSummary {
  hash: string;
  shortHash: string;
  subject: string;
  author: string;
  timestamp: number;
}

export interface GitCommitHistoryPage {
  commits: GitCommitSummary[];
  hasMore: boolean;
}

export interface GitCommitDetail {
  hash: string;
  body: string;
  files: GitFileChange[];
}

export interface GitDiffResult {
  diff: string;
  isBinary: boolean;
  truncated: boolean;
  additions: number;
  deletions: number;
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

/** Rust asks to open an agent in a new background tab for an `orca-lite-msg send`. */
export interface AgentLaunchRequest {
  tabId: string;
  workspacePath: string;
  agentName: string;
  title: string;
  command: string;
  sender: string;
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
