import { memo, useMemo } from "react";
import {
  Bot,
  Check,
  GitBranch,
  Loader2,
  Palette,
  RotateCw,
  Terminal,
} from "lucide-react";
import { getThemeById } from "../lib/themes";
import { useAppStore } from "../store/useAppStore";
import type { TerminalTab } from "../types";

interface StatusBarProps {
  workspaceName: string | null;
  branchName: string | null;
  isGitRepo: boolean;
  tabCount: number;
  activeTab: TerminalTab | null;
  onToggleGitPanel: () => void;
  onOpenAgentHooksModal: () => void;
  onOpenThemeModal: () => void;
  onAddProject: () => void;
}

const StatusBarAgentIndicator = memo(function StatusBarAgentIndicator({
  onClick,
}: {
  onClick: () => void;
}) {
  const summaries = useAppStore((s) => s.agentSummaryByWorkspace);

  const summary = useMemo(() => {
    let waiting = 0;
    let working = 0;
    let done = 0;
    for (const item of Object.values(summaries)) {
      if (item.status === "waiting") waiting += item.count;
      else if (item.status === "working") working += item.count;
      else if (item.status === "done") done += item.count;
    }
    return { waiting, working, done };
  }, [summaries]);

  if (summary.waiting > 0) {
    return (
      <button
        type="button"
        onClick={onClick}
        title="Agents waiting for your reply — click to configure hooks"
        className="flex h-full items-center gap-1.5 px-2 text-amber-500 transition-colors hover:bg-surface-hover"
      >
        <span className="h-1.5 w-1.5 rounded-full bg-amber-500" />
        <span>{summary.waiting} waiting</span>
      </button>
    );
  }

  if (summary.working > 0) {
    return (
      <button
        type="button"
        onClick={onClick}
        title="Agents currently working — click to configure hooks"
        className="flex h-full items-center gap-1.5 px-2 text-accent-text transition-colors hover:bg-surface-hover"
      >
        <Loader2 className="h-3 w-3 animate-spin" />
        <span>{summary.working} working</span>
      </button>
    );
  }

  if (summary.done > 0) {
    return (
      <button
        type="button"
        onClick={onClick}
        title="Agents finished — click to configure hooks"
        className="flex h-full items-center gap-1.5 px-2 text-emerald-500 transition-colors hover:bg-surface-hover"
      >
        <Check className="h-3 w-3" />
        <span>{summary.done} done</span>
      </button>
    );
  }

  return (
    <button
      type="button"
      onClick={onClick}
      title="Configure Agent Status Hooks"
      className="flex h-full items-center gap-1 px-2 text-fg-muted transition-colors hover:bg-surface-hover hover:text-fg"
    >
      <Bot className="h-3 w-3" />
      <span>Hooks</span>
    </button>
  );
});

const StatusBarZoomItem = memo(function StatusBarZoomItem() {
  const fontSize = useAppStore((s) => s.terminalFontSize);

  return (
    <button
      type="button"
      onClick={() => useAppStore.getState().zoomTerminal(0)}
      title="Terminal font size (⌘+ / ⌘- to zoom, click or ⌘0 to reset)"
      className="flex h-full items-center px-2 font-mono text-[10.5px] transition-colors hover:bg-surface-hover hover:text-fg"
    >
      {fontSize}px
    </button>
  );
});

const StatusBarThemeItem = memo(function StatusBarThemeItem({
  onClick,
}: {
  onClick: () => void;
}) {
  const theme = useAppStore((s) => s.theme);
  const themeName = getThemeById(theme).name;

  return (
    <button
      type="button"
      onClick={onClick}
      title="Change Color Theme"
      className="flex h-full items-center gap-1 px-2 transition-colors hover:bg-surface-hover hover:text-fg"
    >
      <Palette className="h-3 w-3 opacity-80" />
      <span>{themeName}</span>
    </button>
  );
});

export const StatusBar = memo(function StatusBar({
  workspaceName,
  branchName,
  isGitRepo,
  tabCount,
  activeTab,
  onToggleGitPanel,
  onOpenAgentHooksModal,
  onOpenThemeModal,
  onAddProject,
}: StatusBarProps) {
  return (
    <footer className="flex h-[22px] shrink-0 select-none items-center justify-between border-t border-line-subtle bg-statusbar text-[11px] text-statusbar-fg">
      {/* Left status items */}
      <div className="flex h-full min-w-0 items-center">
        <button
          type="button"
          onClick={onAddProject}
          title={
            workspaceName
              ? `Active workspace: ${workspaceName} — click to open another folder (⌘O)`
              : "Open Project Folder (⌘O)"
          }
          className="flex h-full shrink-0 items-center gap-1.5 bg-statusbar-badge px-2.5 font-medium text-statusbar-badge-fg transition-colors hover:bg-statusbar-badge-hover"
        >
          <Terminal className="h-3 w-3 shrink-0" />
          <span className="max-w-[140px] truncate">
            {workspaceName ?? "Orca Lite"}
          </span>
        </button>

        {isGitRepo && branchName && (
          <button
            type="button"
            onClick={onToggleGitPanel}
            title="Toggle Source Control — Changes & History (⌘⇧G)"
            className="flex h-full max-w-[200px] items-center gap-1 px-2 transition-colors hover:bg-surface-hover hover:text-fg"
          >
            <GitBranch className="h-3 w-3 shrink-0" />
            <span className="truncate font-mono text-[10.5px]">
              {branchName}
            </span>
          </button>
        )}

        <StatusBarAgentIndicator onClick={onOpenAgentHooksModal} />
      </div>

      {/* Right status items */}
      <div className="flex h-full shrink-0 items-center">
        {activeTab?.status === "exited" ? (
          <button
            type="button"
            onClick={() =>
              useAppStore
                .getState()
                .restartTab(activeTab.workspacePath, activeTab.id)
            }
            title="Shell exited — click to restart terminal"
            className="flex h-full items-center gap-1 px-2 text-amber-500 transition-colors hover:bg-surface-hover"
          >
            <RotateCw className="h-3 w-3" />
            <span>
              Exited
              {activeTab.exitCode !== null ? ` (${activeTab.exitCode})` : ""}
            </span>
          </button>
        ) : (
          tabCount > 0 && (
            <span className="hidden h-full items-center px-2 text-fg-muted sm:flex">
              {tabCount === 1 ? "1 Terminal" : `${tabCount} Terminals`}
            </span>
          )
        )}

        <StatusBarZoomItem />
        <StatusBarThemeItem onClick={onOpenThemeModal} />
      </div>
    </footer>
  );
});
