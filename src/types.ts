export interface Project {
  id: string;
  name: string;
  path: string;
  addedAt: number;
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
  isBare: boolean;
}

export interface RepoInfo {
  isGitRepo: boolean;
  repoRoot: string | null;
  currentBranch: string | null;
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
  | { kind: "data"; data: string }
  | { kind: "exit"; exitCode: number | null };
