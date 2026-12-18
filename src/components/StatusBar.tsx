import { memo, useMemo } from "react";
import {
  Bot,
  Check,
  GitBranch,
  Keyboard,
  Loader2,
  Palette,
  RotateCw,
  Terminal,
} from "lucide-react";
import {
  formatShortcut,
  formatShortcutPair,
  formatTooltip,
} from "../lib/shortcuts";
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

const StatusBarShortcutHint = memo(function StatusBarShortcutHint() {
  const hint = useAppStore((s) => s.shortcutHint);
  if (!hint) return null;

  return (
    <div
      key={hint.id}
      role="status"
      aria-live="polite"
      className="flex min-w-0 items-center gap-2 overflow-hidden px-2.5 text-[12px] text-fg-secondary"
    >
      <Keyboard className="h-3.5 w-3.5 shrink-0 text-accent-icon" />
      <span className="truncate">{hint.label}</span>
      <kbd className="shrink-0 rounded-[4px] border border-line-strong bg-surface px-2 py-0.5 font-mono text-[12px] font-medium leading-none tracking-[0.04em] text-fg">
        {hint.keys}
      </kbd>
    </div>
  );
});

const StatusBarZoomItem = memo(function StatusBarZoomItem() {
  const fontSize = useAppStore((s) => s.terminalFontSize);
  const keybindings = useAppStore((s) => s.keybindings);
  const zoomPair = formatShortcutPair("zoomIn", "zoomOut", keybindings);
  const resetLabel = formatShortcut("zoomReset", keybindings);
  const titleParts = [
    zoomPair ? `${zoomPair} to zoom` : null,
    resetLabel ? `click or ${resetLabel} to reset` : "click to reset",
  ].filter(Boolean);

  return (
    <button
      type="button"
      onClick={() => {
        const store = useAppStore.getState();
        store.showShortcutHint("zoomReset");
        store.zoomTerminal(0);
      }}
      title={`Terminal font size (${titleParts.join(", ")})`}
      className="flex h-full items-center px-2.5 font-mono text-[11px] transition-colors hover:bg-surface-hover hover:text-fg"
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
      className="flex h-full items-center gap-1.5 px-2.5 transition-colors hover:bg-surface-hover hover:text-fg"
    >
      <Palette className="h-3.5 w-3.5 opacity-80" />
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
  const keybindings = useAppStore((s) => s.keybindings);

  return (
    <footer className="flex h-[30px] shrink-0 select-none items-center justify-between border-t border-line-subtle bg-statusbar text-[12px] text-statusbar-fg">
      {/* Left status items */}
      <div className="flex h-full min-w-0 items-center">
        <button
          type="button"
          onClick={() => {
            useAppStore.getState().showShortcutHint("addProject");
            onAddProject();
          }}
          title={formatTooltip(
            workspaceName
              ? `Active workspace: ${workspaceName} — click to open another folder`
              : "Open Project Folder",
            "addProject",
            keybindings,
          )}
          className="flex h-full shrink-0 items-center gap-1.5 bg-statusbar-badge px-3 font-medium text-statusbar-badge-fg transition-colors hover:bg-statusbar-badge-hover"
        >
          <Terminal className="h-3.5 w-3.5 shrink-0" />
          <span className="max-w-[140px] truncate">
            {workspaceName ?? "Orca Lite"}
          </span>
        </button>

        {isGitRepo && branchName && (
          <button
            type="button"
            onClick={() => {
              useAppStore.getState().showShortcutHint("toggleGitPanel");
              onToggleGitPanel();
            }}
            title={formatTooltip(
              "Toggle Source Control — Changes & History",
              "toggleGitPanel",
              keybindings,
            )}
            className="flex h-full max-w-[200px] items-center gap-1.5 px-2.5 transition-colors hover:bg-surface-hover hover:text-fg"
          >
            <GitBranch className="h-3.5 w-3.5 shrink-0" />
            <span className="truncate font-mono text-[11px]">
              {branchName}
            </span>
          </button>
        )}

        <StatusBarAgentIndicator onClick={onOpenAgentHooksModal} />
      </div>

      {/* Discreet click-triggered shortcut hint */}
      <StatusBarShortcutHint />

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
