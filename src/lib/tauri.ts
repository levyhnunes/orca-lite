import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import {
  isPermissionGranted,
  requestPermission,
  sendNotification,
} from "@tauri-apps/plugin-notification";
import { openUrl } from "@tauri-apps/plugin-opener";
import type {
  AgentIntegrationInfo,
  CreateWorktreeResult,
  GitBranchInfo,
  GitCommitDetail,
  GitCommitHistoryPage,
  GitDiffResult,
  GitFileChange,
  GitFileStatus,
  GitSyncResult,
  PersistedState,
  PtyEvent,
  RepoInfo,
  WatchedProjectInput,
} from "../types";

export function subscribeTauriEvent<T>(
  eventName: string,
  handler: (payload: T) => void,
  errorLabel: string,
): () => void {
  let unlisten: (() => void) | undefined;
  let disposed = false;

  listen<T>(eventName, (event) => {
    handler(event.payload);
  })
    .then((fn) => {
      if (disposed) fn();
      else unlisten = fn;
    })
    .catch((err) => console.error(`${errorLabel}:`, err));

  return () => {
    disposed = true;
    unlisten?.();
  };
}

const FRAME_DATA = 0;
const FRAME_EXIT = 1;

export async function pickFolder(): Promise<string | null> {
  const selected = await open({
    directory: true,
    multiple: false,
    title: "Select project folder",
  });
  return typeof selected === "string" ? selected : null;
}

const ALLOWED_EXTERNAL_PROTOCOLS = new Set([
  "http:",
  "https:",
  "mailto:",
  "tel:",
]);

export async function openExternalUrl(url: string): Promise<void> {
  let normalized: string;
  try {
    const parsed = new URL(url);
    if (!ALLOWED_EXTERNAL_PROTOCOLS.has(parsed.protocol)) return;
    // tauri-plugin-opener validates URL scopes with case-sensitive globs (e.g. "https://*").
    normalized = url.replace(/^[a-z][a-z0-9+.-]*:/i, (scheme) =>
      scheme.toLowerCase(),
    );
  } catch {
    return;
  }

  try {
    await openUrl(normalized);
  } catch (err) {
    console.error("Failed to open external url:", err);
  }
}

let cachedNotificationPermission: boolean | null = null;
let pendingPermissionCheck: Promise<boolean> | null = null;

/**
 * Ensures OS notification permission is granted, caching the result so repeated
 * agent transitions don't incur extra IPC calls or overlapping prompts.
 */
export function ensureNotificationPermission(
  forceRecheck = false,
): Promise<boolean> {
  if (!forceRecheck && cachedNotificationPermission !== null) {
    return Promise.resolve(cachedNotificationPermission);
  }
  if (pendingPermissionCheck) {
    return pendingPermissionCheck;
  }

  pendingPermissionCheck = (async () => {
    try {
      let granted = await isPermissionGranted();
      if (!granted) {
        granted = (await requestPermission()) === "granted";
      }
      cachedNotificationPermission = granted;
      return granted;
    } catch {
      cachedNotificationPermission = false;
      return false;
    } finally {
      pendingPermissionCheck = null;
    }
  })();

  return pendingPermissionCheck;
}

export async function sendDesktopNotification(
  title: string,
  body?: string,
): Promise<boolean> {
  const granted = await ensureNotificationPermission();
  if (!granted) return false;
  try {
    sendNotification(body ? { title, body } : { title });
    return true;
  } catch (err) {
    console.error("Failed to send desktop notification:", err);
    return false;
  }
}

export function loadPersistedState(): Promise<PersistedState> {
  return invoke<PersistedState>("load_state");
}

export function savePersistedState(state: PersistedState): Promise<void> {
  return invoke("save_state", { state });
}

export function canonicalizeDirectory(path: string): Promise<string | null> {
  return invoke<string | null>("canonicalize_directory", { path });
}

export function openNativeEmojiPicker(): Promise<boolean> {
  return invoke<boolean>("open_emoji_picker");
}

export function gitInspectRepo(path: string): Promise<RepoInfo> {
  return invoke<RepoInfo>("git_inspect_repo", { path });
}

export function gitSyncWatchers(
  projects: WatchedProjectInput[],
): Promise<void> {
  return invoke("git_sync_watchers", { projects });
}

export function gitProbeNonGitProjects(
  projects: WatchedProjectInput[],
): Promise<void> {
  return invoke("git_probe_non_git_projects", { projects });
}

export function gitListBranches(repoPath: string): Promise<GitBranchInfo[]> {
  return invoke<GitBranchInfo[]>("git_list_branches", { repoPath });
}

export function gitFetch(repoPath: string): Promise<GitSyncResult> {
  return invoke<GitSyncResult>("git_fetch", { repoPath });
}

export function gitPull(
  repoPath: string,
  targetBranch?: string,
): Promise<GitSyncResult> {
  return invoke<GitSyncResult>("git_pull", {
    repoPath,
    targetBranch: targetBranch || undefined,
  });
}

export function gitCreateWorktree(params: {
  repoPath: string;
  branchName: string;
  baseRef?: string;
}): Promise<CreateWorktreeResult> {
  return invoke<CreateWorktreeResult>("git_create_worktree", params);
}

export function gitRemoveWorktree(params: {
  repoPath: string;
  worktreePath: string;
  force: boolean;
  deleteBranch: boolean;
  branchName?: string | null;
}): Promise<void> {
  return invoke("git_remove_worktree", params);
}

export function gitPendingChanges(repoPath: string): Promise<GitFileChange[]> {
  return invoke<GitFileChange[]>("git_pending_changes", { repoPath });
}

export function gitCommitHistory(params: {
  repoPath: string;
  limit?: number;
  skip?: number;
}): Promise<GitCommitHistoryPage> {
  return invoke<GitCommitHistoryPage>("git_commit_history", params);
}

export function gitCommitFiles(
  repoPath: string,
  commitHash: string,
): Promise<GitCommitDetail> {
  return invoke<GitCommitDetail>("git_commit_files", { repoPath, commitHash });
}

export function gitWorkingDiff(params: {
  repoPath: string;
  filePath: string;
  status: GitFileStatus;
  oldPath?: string | null;
  fullFile?: boolean;
}): Promise<GitDiffResult> {
  return invoke<GitDiffResult>("git_working_diff", params);
}

export function gitCommitDiff(params: {
  repoPath: string;
  commitHash: string;
  filePath: string;
  oldPath?: string | null;
  fullFile?: boolean;
}): Promise<GitDiffResult> {
  return invoke<GitDiffResult>("git_commit_diff", params);
}

export function ptySpawn(
  id: string,
  tabId: string,
  cwd: string,
  title: string,
  initialInput: string | null,
  cols: number,
  rows: number,
  onEvent: (event: PtyEvent) => void,
): Promise<void> {
  const channel = new Channel<ArrayBuffer>();
  channel.onmessage = (buffer) => {
    const bytes = new Uint8Array(buffer);
    if (bytes.length === 0) return;

    if (bytes[0] === FRAME_DATA) {
      onEvent({ kind: "data", data: bytes.subarray(1) });
    } else if (bytes[0] === FRAME_EXIT) {
      const exitCode =
        bytes.length >= 5
          ? new DataView(buffer, bytes.byteOffset + 1, 4).getUint32(0, true)
          : null;
      onEvent({ kind: "exit", exitCode });
    }
  };

  return invoke("pty_spawn", {
    id,
    tabId,
    cwd,
    title,
    initialInput,
    cols,
    rows,
    onEvent: channel,
  });
}

/** Keeps the tab title that agents see in `orca-lite-msg list` in sync. */
export function messagingSetTabTitle(tabId: string, title: string): Promise<void> {
  return invoke("messaging_set_tab_title", { tabId, title });
}

/** Drops closed tabs and their queued agent messages. */
export function messagingRemoveTabs(tabIds: string[]): Promise<void> {
  return invoke("messaging_remove_tabs", { tabIds });
}

export function getAgentIntegrations(): Promise<AgentIntegrationInfo[]> {
  return invoke<AgentIntegrationInfo[]>("get_agent_integrations");
}

export function installAgentHook(
  agentId: string,
): Promise<AgentIntegrationInfo[]> {
  return invoke<AgentIntegrationInfo[]>("install_agent_hook", { agentId });
}

export function uninstallAgentHook(
  agentId: string,
): Promise<AgentIntegrationInfo[]> {
  return invoke<AgentIntegrationInfo[]>("uninstall_agent_hook", { agentId });
}

export function ptyWrite(id: string, data: string): Promise<void> {
  return invoke("pty_write", { id, data });
}

export function ptyResize(
  id: string,
  cols: number,
  rows: number,
): Promise<void> {
  return invoke("pty_resize", { id, cols, rows });
}

export function ptyKill(id: string): Promise<void> {
  return invoke("pty_kill", { id });
}
