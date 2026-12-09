import { Channel, invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import type { PersistedState, PtyEvent, RepoInfo, WorktreeInfo } from "../types";

export function decodeBase64ToBytes(base64: string): Uint8Array {
  const binary = atob(base64);
  const len = binary.length;
  const bytes = new Uint8Array(len);
  for (let i = 0; i < len; i++) {
    bytes[i] = binary.charCodeAt(i);
  }
  return bytes;
}

export async function pickFolder(): Promise<string | null> {
  const selected = await open({
    directory: true,
    multiple: false,
    title: "Selecionar pasta do projeto",
  });
  if (typeof selected === "string") {
    return selected;
  }
  return null;
}

export async function openExternalUrl(url: string): Promise<void> {
  try {
    await openUrl(url);
  } catch (err) {
    console.error("Failed to open external url:", err);
  }
}

export async function loadPersistedState(): Promise<PersistedState> {
  return invoke<PersistedState>("load_state");
}

export async function savePersistedState(state: PersistedState): Promise<void> {
  return invoke("save_state", { state });
}

export async function validateDirectory(path: string): Promise<boolean> {
  return invoke<boolean>("validate_directory", { path });
}

export async function gitInspectRepo(path: string): Promise<RepoInfo> {
  return invoke<RepoInfo>("git_inspect_repo", { path });
}

export async function gitListBranches(repoPath: string): Promise<string[]> {
  return invoke<string[]>("git_list_branches", { repoPath });
}

export async function gitCreateWorktree(params: {
  repoPath: string;
  branchName: string;
  baseRef?: string | null;
  customPath?: string | null;
}): Promise<WorktreeInfo> {
  return invoke<WorktreeInfo>("git_create_worktree", {
    repoPath: params.repoPath,
    branchName: params.branchName,
    baseRef: params.baseRef ?? null,
    customPath: params.customPath ?? null,
  });
}

export async function gitRemoveWorktree(params: {
  repoPath: string;
  worktreePath: string;
  force: boolean;
  deleteBranch: boolean;
  branchName?: string | null;
}): Promise<void> {
  return invoke("git_remove_worktree", {
    repoPath: params.repoPath,
    worktreePath: params.worktreePath,
    force: params.force,
    deleteBranch: params.deleteBranch,
    branchName: params.branchName ?? null,
  });
}

export async function ptySpawn(
  id: string,
  cwd: string,
  cols: number,
  rows: number,
  onEvent: (event: PtyEvent) => void,
): Promise<void> {
  const channel = new Channel<PtyEvent>();
  channel.onmessage = onEvent;
  return invoke("pty_spawn", {
    id,
    cwd,
    cols,
    rows,
    onEvent: channel,
  });
}

export async function ptyWrite(id: string, data: string): Promise<void> {
  return invoke("pty_write", { id, data });
}

export async function ptyResize(
  id: string,
  cols: number,
  rows: number,
): Promise<void> {
  return invoke("pty_resize", { id, cols, rows });
}

export async function ptyKill(id: string): Promise<void> {
  return invoke("pty_kill", { id });
}
