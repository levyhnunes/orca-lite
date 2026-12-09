export interface Project {
  id: string;
  name: string;
  path: string;
}

export interface PersistedState {
  projects: Project[];
  lastWorkspacePath: string | null;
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
  restartNonce: number;
}

export type PtyEvent =
  | { kind: "data"; data: Uint8Array }
  | { kind: "exit"; exitCode: number | null };
