import type {
  AgentHookEvent,
  AgentStatus,
  AgentStatusReason,
  TabAgentState,
  TerminalTab,
  WorkspaceAgentSummary,
} from "../types";

export const BELL_USER_INPUT_GRACE_MS = 1500;
export const SPINNER_MIN_WORK_MS = 800;

const BRAILLE_SPINNER_RE = /[\u2801-\u28ff]/;
const WAITING_KEYWORDS_RE =
  /permission|approve|approval|confirm|question|input|waiting|needs your|elicitation|aguardando|permiss|resposta|aprova/i;

interface ParsedTerminalSignal {
  status: AgentStatus;
  reason?: AgentStatusReason;
  message?: string;
}

function compactText(raw: string, maxLen = 120): string | undefined {
  const normalized = raw.replace(/\s+/g, " ").trim();
  if (!normalized) return undefined;
  return normalized.length > maxLen
    ? `${normalized.slice(0, maxLen)}…`
    : normalized;
}

function classifyNotificationText(text: string): ParsedTerminalSignal {
  const message = compactText(text);
  if (message && WAITING_KEYWORDS_RE.test(message)) {
    return { status: "waiting", message };
  }
  return { status: "done", message };
}

/**
 * Parses OSC 9 payloads:
 * - ConEmu / Ghostty progress: `4;<state>[;<progress>]`
 * - Desktop notification: `<message>`
 */
function parseOsc9Payload(
  data: string,
  wasWorking: boolean,
): ParsedTerminalSignal | null {
  if (!data) return null;

  if (data.startsWith("4;")) {
    const state = data.split(";")[1];
    if (state === "1" || state === "3") {
      return { status: "working" };
    }
    if (state === "2") {
      return { status: "waiting", reason: "error" };
    }
    if (state === "4") {
      return { status: "waiting" };
    }
    if (state === "0") {
      return { status: wasWorking ? "done" : "idle" };
    }
    return null;
  }

  return classifyNotificationText(data);
}

/**
 * Parses OSC 777 payloads: `notify;<title>;<body>`
 */
function parseOsc777Payload(data: string): ParsedTerminalSignal | null {
  if (!data.startsWith("notify;")) return null;
  const rest = data.slice("notify;".length);
  const sepIdx = rest.indexOf(";");
  const title = sepIdx === -1 ? rest : rest.slice(0, sepIdx);
  const body = sepIdx === -1 ? "" : rest.slice(sepIdx + 1);
  const combined = [title.trim(), body.trim()].filter(Boolean).join(" — ");
  if (!combined) return null;
  return classifyNotificationText(combined);
}

/**
 * Per-PTY agent status state machine owned by TerminalSession.
 * Handles hook precedence, fallback xterm signals, and user dismissals locally,
 * returning true only when the projected TabAgentState actually changed.
 */
export class AgentSessionTracker {
  private state: TabAgentState | null = null;
  private hookControlled = false;
  private workingSince: number | null = null;
  private titleSpinning = false;
  private lastUserInputAt = 0;

  getState(): TabAgentState | null {
    return this.state;
  }

  private setState(next: Omit<TabAgentState, "updatedAt"> | null): boolean {
    if (next === null || next.status === "idle") {
      if (this.state === null) return false;
      this.state = null;
      return true;
    }

    const prev = this.state;
    if (
      prev &&
      prev.status === next.status &&
      prev.source === next.source &&
      prev.reason === next.reason &&
      prev.agentName === next.agentName &&
      prev.message === next.message
    ) {
      return false;
    }

    this.state = { ...next, updatedAt: Date.now() };
    return true;
  }

  private applyTerminalSignal(signal: ParsedTerminalSignal): boolean {
    if (this.hookControlled) return false;
    return this.setState({
      status: signal.status,
      source: "terminal",
      reason: signal.reason,
      message: signal.message,
    });
  }

  handleHookEvent(event: AgentHookEvent): boolean {
    if (event.status === "idle") {
      this.hookControlled = false;
      this.workingSince = null;
      this.titleSpinning = false;
      return this.setState(null);
    }

    this.hookControlled = true;
    return this.setState({
      status: event.status,
      source: "hook",
      reason: event.reason,
      agentName: event.agentName,
      message: event.message,
    });
  }

  handleOsc9(data: string): boolean {
    if (this.hookControlled) return false;
    const signal = parseOsc9Payload(data, this.workingSince !== null);
    if (!signal) return false;
    if (signal.status === "working") {
      this.workingSince ??= Date.now();
    } else {
      this.workingSince = null;
    }
    return this.applyTerminalSignal(signal);
  }

  handleOsc777(data: string): boolean {
    if (this.hookControlled) return false;
    const signal = parseOsc777Payload(data);
    if (!signal) return false;
    this.workingSince = null;
    return this.applyTerminalSignal(signal);
  }

  handleTitleChange(title: string): boolean {
    if (this.hookControlled) return false;
    const spinning = BRAILLE_SPINNER_RE.test(title);
    if (spinning && !this.titleSpinning) {
      this.titleSpinning = true;
      this.workingSince ??= Date.now();
      return this.applyTerminalSignal({ status: "working" });
    }
    if (!spinning && this.titleSpinning) {
      this.titleSpinning = false;
      const workedMs =
        this.workingSince !== null ? Date.now() - this.workingSince : 0;
      this.workingSince = null;
      return this.applyTerminalSignal({
        status: workedMs >= SPINNER_MIN_WORK_MS ? "done" : "idle",
      });
    }
    return false;
  }

  handleBell(attached: boolean): boolean {
    if (this.hookControlled) return false;
    if (attached && Date.now() - this.lastUserInputAt < BELL_USER_INPUT_GRACE_MS) {
      // Ignore interactive shell bells (e.g. Backspace on empty prompt / Tab completion).
      return false;
    }
    return this.applyTerminalSignal({
      status:
        this.titleSpinning || this.workingSince !== null ? "waiting" : "done",
    });
  }

  /**
   * `interrupted` is Esc or Ctrl+C: agents like Claude Code send no Stop hook when a turn
   * is interrupted or a permission prompt is denied, so a hook-driven working/waiting
   * state would otherwise stay stuck until the next prompt.
   */
  handleUserKey(submittedEnter: boolean, interrupted = false): boolean {
    this.lastUserInputAt = Date.now();
    if (!this.state) return false;
    if (
      this.state.status === "done" ||
      (interrupted && this.state.source === "hook") ||
      (this.state.status === "waiting" &&
        this.state.source === "terminal" &&
        submittedEnter)
    ) {
      return this.setState(null);
    }
    return false;
  }

  dismissDone(): boolean {
    if (this.state?.status !== "done") return false;
    return this.setState(null);
  }

  reset(): boolean {
    this.hookControlled = false;
    this.workingSince = null;
    this.titleSpinning = false;
    return this.setState(null);
  }
}

const STATUS_PRIORITY: Record<AgentStatus, number> = {
  idle: 0,
  done: 1,
  working: 2,
  waiting: 3,
};

export function areWorkspaceSummariesEqual(
  a: WorkspaceAgentSummary | undefined,
  b: WorkspaceAgentSummary | undefined,
): boolean {
  if (a === b) return true;
  if (!a || !b) return false;
  return (
    a.status === b.status &&
    a.count === b.count &&
    a.reason === b.reason &&
    a.agentName === b.agentName &&
    a.message === b.message
  );
}

/**
 * Aggregates agent states across all tabs of a single workspace.
 * Priority: waiting > working > done > idle.
 */
export function aggregateWorkspaceAgentStatus(
  tabs: TerminalTab[] | undefined,
  agentStateByTabId: Record<string, TabAgentState>,
): WorkspaceAgentSummary | undefined {
  if (!tabs || tabs.length === 0) return undefined;

  let bestStatus: AgentStatus = "idle";
  let bestState: TabAgentState | null = null;
  let matchingCount = 0;

  for (const tab of tabs) {
    const state = agentStateByTabId[tab.id];
    if (!state || state.status === "idle") continue;

    const prio = STATUS_PRIORITY[state.status];
    const bestPrio = STATUS_PRIORITY[bestStatus];
    if (prio > bestPrio) {
      bestStatus = state.status;
      bestState = state;
      matchingCount = 1;
    } else if (prio === bestPrio) {
      matchingCount += 1;
      if (bestState && state.updatedAt > bestState.updatedAt) {
        bestState = state;
      }
    }
  }

  if (bestStatus === "idle" || !bestState) return undefined;

  return {
    status: bestStatus,
    count: matchingCount,
    reason: bestState.reason,
    agentName: bestState.agentName,
    message: bestState.message,
  };
}

/**
 * Rolls up pre-computed workspace summaries across a collapsed project and its worktrees.
 */
export function aggregateWorkspaceSummaries(
  workspacePaths: string[],
  summaryByWorkspace: Record<string, WorkspaceAgentSummary>,
): WorkspaceAgentSummary | undefined {
  let best: WorkspaceAgentSummary | undefined;

  for (const path of workspacePaths) {
    const summary = summaryByWorkspace[path];
    if (!summary || summary.status === "idle") continue;

    if (!best || STATUS_PRIORITY[summary.status] > STATUS_PRIORITY[best.status]) {
      best = { ...summary };
    } else if (summary.status === best.status) {
      best = { ...best, count: best.count + summary.count };
    }
  }

  return best;
}
